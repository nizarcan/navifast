//! A converted HTTP body is a forward stream, regardless of estimated lengths.
//! Network reads and cache persistence run on a bounded read-ahead thread so
//! jitter or disk writes never stall audio decoding.
use super::*;

const FORWARD_QUEUE_BLOCKS: usize = READ_AHEAD_BLOCKS;
const FORWARD_CHUNK: usize = 64 * 1024;

#[derive(Default)]
struct ForwardAhead {
    state: Mutex<ForwardState>,
    changed: Condvar,
}

#[derive(Default)]
struct ForwardState {
    blocks: VecDeque<io::Result<Vec<u8>>>,
    eof_total: Option<u64>,
    finished: bool,
    stopped: bool,
}

pub(crate) struct ForwardSource {
    ahead: Option<Arc<ForwardAhead>>,
    cache: Option<super::super::cache::Lease>,
    cached_length: Option<u64>,
    position: u64,
    pending: Vec<u8>,
    pending_offset: usize,
    cached_start: u64,
    current: Arc<AtomicU64>,
    generation: u64,
    guard: Option<Arc<AtomicU8>>,
}

impl ForwardSource {
    #[cfg(test)]
    pub fn open(
        http: reqwest::blocking::Client,
        url: reqwest::Url,
        current: Arc<AtomicU64>,
        generation: u64,
        guard: Option<Arc<AtomicU8>>,
    ) -> io::Result<Self> {
        Self::open_cached(http, url, current, generation, guard, None)
    }
    pub(crate) fn open_cached(
        http: impl Into<StreamHttp>,
        url: reqwest::Url,
        current: Arc<AtomicU64>,
        generation: u64,
        guard: Option<Arc<AtomicU8>>,
        cache: Option<super::super::cache::Lease>,
    ) -> io::Result<Self> {
        check_generation(&current, generation, guard.as_deref())?;
        if let Some(length) = cache
            .as_ref()
            .and_then(super::super::cache::Lease::complete_length)
        {
            return Ok(Self {
                ahead: None,
                cache,
                cached_length: Some(length),
                position: 0,
                pending: Vec::new(),
                pending_offset: 0,
                cached_start: 0,
                current,
                generation,
                guard,
            });
        }
        let response = http
            .into()
            .client()?
            .get(url)
            .send()
            .map_err(|e| io::Error::other(super::super::api::network_error(e)))?
            .error_for_status()
            .map_err(|e| io::Error::other(super::super::api::network_error(e)))?;
        if response.status().is_redirection() {
            return Err(io::Error::other(
                "The audio request was redirected. Use your server's final URL.",
            ));
        }
        let ahead = Arc::new(ForwardAhead::default());
        let worker = ahead.clone();
        let worker_current = current.clone();
        let worker_guard = guard.clone();
        let worker_cache = cache.clone();
        std::thread::Builder::new()
            .name("navifast-forward".into())
            .spawn(move || {
                forward_reader(
                    response,
                    worker_cache,
                    &worker,
                    &worker_current,
                    generation,
                    worker_guard.as_deref(),
                );
            })?;
        Ok(Self {
            ahead: Some(ahead),
            cache,
            cached_length: None,
            position: 0,
            pending: Vec::new(),
            pending_offset: 0,
            cached_start: 0,
            current,
            generation,
            guard,
        })
    }
}

fn forward_reader(
    mut response: reqwest::blocking::Response,
    cache: Option<super::super::cache::Lease>,
    ahead: &ForwardAhead,
    current: &AtomicU64,
    generation: u64,
    guard: Option<&AtomicU8>,
) {
    let mut cache_buf = if cache.is_some() {
        Vec::with_capacity(BLOCK as usize)
    } else {
        Vec::new()
    };
    let mut total = 0u64;
    loop {
        {
            let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
            while !state.stopped
                && check_generation(current, generation, guard).is_ok()
                && state.blocks.len() >= FORWARD_QUEUE_BLOCKS
            {
                state = ahead.changed.wait(state).unwrap_or_else(|p| p.into_inner());
            }
            if state.stopped || check_generation(current, generation, guard).is_err() {
                return;
            }
        }
        let mut chunk = vec![0u8; FORWARD_CHUNK];
        match response.read(&mut chunk) {
            Ok(0) => {
                let mut stored_eof = false;
                if check_generation(current, generation, guard).is_ok()
                    && let Some(cache) = &cache
                {
                    if !cache_buf.is_empty() {
                        cache.store(total - cache_buf.len() as u64, &cache_buf, None);
                        cache_buf.clear();
                    }
                    stored_eof = true;
                }
                let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
                if stored_eof && !state.stopped {
                    state.eof_total = Some(total);
                }
                state.finished = true;
                ahead.changed.notify_one();
                return;
            }
            Ok(count) => {
                chunk.truncate(count);
                if check_generation(current, generation, guard).is_err() {
                    return;
                }
                if let Some(cache) = &cache {
                    let mut slice = chunk.as_slice();
                    while !slice.is_empty() {
                        let take = slice.len().min(BLOCK as usize - cache_buf.len());
                        cache_buf.extend_from_slice(&slice[..take]);
                        slice = &slice[take..];
                        total += take as u64;
                        if cache_buf.len() == BLOCK as usize {
                            cache.store(total - BLOCK, &cache_buf, None);
                            cache_buf.clear();
                        }
                    }
                } else {
                    total += count as u64;
                }
                let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
                if state.stopped {
                    return;
                }
                state.blocks.push_back(Ok(chunk));
                ahead.changed.notify_one();
            }
            Err(error) => {
                let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
                if !state.stopped {
                    state.blocks.push_back(Err(io::Error::new(
                        error.kind(),
                        "The converted audio stream was interrupted. Retry or choose another quality.",
                    )));
                    state.finished = true;
                    ahead.changed.notify_one();
                }
                return;
            }
        }
    }
}

impl Drop for ForwardSource {
    fn drop(&mut self) {
        if let Some(ahead) = &self.ahead {
            let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
            state.stopped = true;
            state.blocks.clear();
            ahead.changed.notify_one();
        }
    }
}

impl Read for ForwardSource {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        check_generation(&self.current, self.generation, self.guard.as_deref())?;
        if buffer.is_empty() {
            return Ok(0);
        }
        if let Some(length) = self.cached_length {
            if self.position >= length {
                return Ok(0);
            }
            // Decode reads can be tiny. Verify each disk block once and reuse it.
            if self.position >= self.cached_start + self.pending.len() as u64 {
                self.pending = self
                    .cache
                    .as_ref()
                    .and_then(|cache| cache.read(self.position, BLOCK as usize))
                    .ok_or_else(|| {
                        io::Error::other(
                            "Cached audio is unavailable. Clear the audio cache in Settings and try again.",
                        )
                    })?;
                self.cached_start = self.position;
            }
            let offset = (self.position - self.cached_start) as usize;
            let count = (self.pending.len() - offset)
                .min(buffer.len())
                .min((length - self.position) as usize);
            buffer[..count].copy_from_slice(&self.pending[offset..offset + count]);
            self.position += count as u64;
            return Ok(count);
        }
        if self.pending_offset >= self.pending.len() {
            let ahead = self.ahead.as_ref().expect("network source");
            let mut state = ahead.state.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                check_generation(&self.current, self.generation, self.guard.as_deref())?;
                if let Some(block) = state.blocks.pop_front() {
                    ahead.changed.notify_one();
                    self.pending = block?;
                    self.pending_offset = 0;
                    break;
                }
                if state.finished {
                    let eof_total = state.eof_total.take();
                    drop(state);
                    // Only publish completion once the consumer has read through EOF.
                    if let (Some(total), Some(cache)) = (eof_total, &self.cache) {
                        cache.finish(total);
                    }
                    return Ok(0);
                }
                state = ahead
                    .changed
                    .wait_timeout(state, CANCEL_POLL)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
        }
        let count = (self.pending.len() - self.pending_offset).min(buffer.len());
        buffer[..count]
            .copy_from_slice(&self.pending[self.pending_offset..self.pending_offset + count]);
        self.pending_offset += count;
        self.position += count as u64;
        Ok(count)
    }
}
impl Seek for ForwardSource {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Converted audio uses server time offsets, not byte seeking.",
        ))
    }
}
impl MediaSource for ForwardSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        self.cached_length
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navidrome::test_server::Server;
    #[test]
    fn unknown_length_and_chunked_streams_do_not_require_ranges_or_fake_lengths() {
        for chunked in [false, true] {
            let server = Server::spawn(move |request| {
                assert!(!request.to_lowercase().contains("range:"));
                if chunked {
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n".to_vec()
                } else {
                    b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabcdef".to_vec()
                }
            });
            let current = Arc::new(AtomicU64::new(1));
            let http =
                crate::navidrome::api::Client::stream_client(&crate::settings::ProxyConfig::Off)
                    .unwrap();
            let mut source = ForwardSource::open(
                http,
                reqwest::Url::parse(&server.url).unwrap(),
                current.clone(),
                1,
                None,
            )
            .unwrap();
            assert_eq!(source.byte_len(), None);
            assert!(!source.is_seekable());
            assert!(source.seek(SeekFrom::Start(1)).is_err());
            let mut bytes = Vec::new();
            source.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"abcdef");
            current.store(2, Ordering::Release);
            assert_eq!(
                source.read(&mut [0; 1]).unwrap_err().kind(),
                io::ErrorKind::Interrupted
            );
        }
    }
    #[test]
    fn redirects_and_failed_encoders_never_return_a_fallback_source() {
        for status in ["302 Found", "500 Internal Server Error"] {
            let server = Server::spawn(move |_| {
                crate::navidrome::test_server::response(
                    status,
                    "Location: http://example.invalid/\r\n",
                    b"failed",
                )
            });
            let http =
                crate::navidrome::api::Client::stream_client(&crate::settings::ProxyConfig::Off)
                    .unwrap();
            assert!(
                ForwardSource::open(
                    http,
                    reqwest::Url::parse(&server.url).unwrap(),
                    Arc::new(AtomicU64::new(1)),
                    1,
                    None
                )
                .is_err()
            );
        }
    }
}
