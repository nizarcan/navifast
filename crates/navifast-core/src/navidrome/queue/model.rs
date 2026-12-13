//! tear-pbt model of the queue: seeded sequences of queue actions against the
//! real `Queue`, checking the rules in `docs/_reference/queue.md` and the
//! checkpoint invariant (`Snapshot::valid`) after every step.
use super::{Advance, Queue, snapshot::Snapshot};
use crate::navidrome::api::Song;
use rand::SeedableRng;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use tear_pbt::prelude::*;

#[derive(Clone, Debug, Arbitrary)]
enum Act {
    #[arbitrary(weight = 2)]
    Start {
        #[arbitrary(with = r#gen::usize_range(1..=3))]
        len: usize,
        #[arbitrary(with = r#gen::usize_range(0..=3))]
        index: usize,
    },
    #[arbitrary(weight = 3)]
    Add {
        #[arbitrary(with = r#gen::usize_range(1..=2))]
        count: usize,
        next: bool,
    },
    #[arbitrary(weight = 2)]
    Reserve {
        next: bool,
    },
    #[arbitrary(weight = 2)]
    Resolve {
        #[arbitrary(with = r#gen::usize_range(0..=7))]
        pick: usize,
        #[arbitrary(with = r#gen::usize_range(0..=2))]
        count: usize,
    },
    #[arbitrary(weight = 4)]
    Advance,
    #[arbitrary(weight = 3)]
    Previous,
    #[arbitrary(weight = 2)]
    Play {
        #[arbitrary(with = r#gen::usize_range(0..=7))]
        pick: usize,
    },
    #[arbitrary(weight = 2)]
    Remove {
        #[arbitrary(with = r#gen::usize_range(0..=7))]
        pick: usize,
    },
    #[arbitrary(weight = 2)]
    Move {
        #[arbitrary(with = r#gen::usize_range(0..=7))]
        pick: usize,
        up: bool,
    },
    Clear,
    #[arbitrary(weight = 3)]
    AddAutomatic,
    ClearAutomatic,
    #[arbitrary(weight = 3)]
    RepeatAll {
        on: bool,
    },
    /// Seeded, so a failure replays with the same order.
    #[arbitrary(weight = 2)]
    Shuffle {
        on: bool,
        #[arbitrary(with = r#gen::u64_range(0..=3))]
        seed: u64,
    },
}

struct App {
    q: Queue,
    tokens: Vec<u64>,
    songs: usize,
}

fn song(id: String) -> Song {
    Song {
        id,
        duration: 60.0,
        ..Default::default()
    }
}

fn ids(q: &Queue) -> Vec<u64> {
    q.upcoming().iter().map(|e| e.id).collect()
}
fn cur(q: &Queue) -> Option<u64> {
    q.current().map(|e| e.id)
}
fn snap(q: &Queue) -> Value {
    let mut v = serde_json::to_value(q.snapshot()).expect("snapshot serializes");
    // `removed` is a HashSet; compare it in a stable order.
    if let Some(removed) = v["removed"].as_array_mut() {
        removed.sort_by_key(|i| i.as_u64());
    }
    v
}
fn preview(q: &Queue) -> usize {
    snap(q)["preview"].as_u64().unwrap_or(0) as usize
}
fn repeat(q: &Queue) -> bool {
    snap(q)["repeat"].as_bool().unwrap_or(false)
}

fn ensure(ok: bool, name: &str, msg: impl FnOnce() -> String) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("{name}: {}", msg()))
    }
}

/// `after` must be `before` with at most its unstarted repeat cycle dropped.
fn keeps(before: &[u64], after: &[u64], preview: usize) -> bool {
    after.len() <= before.len()
        && after.len() >= before.len() - preview
        && before[..after.len()] == *after
}

impl App {
    fn new_songs(&mut self, count: usize) -> Vec<Song> {
        (0..count)
            .map(|_| {
                self.songs += 1;
                // A few song IDs repeat, so duplicate occurrences happen.
                song(format!("m{}", self.songs % 3))
            })
            .collect()
    }

    fn apply(&mut self, a: Act) -> Result<Value, String> {
        let before = ids(&self.q);
        let current = cur(&self.q);
        let preview = preview(&self.q);
        let manual = self.q.manual_len();
        let rep = repeat(&self.q);
        let pick = |p: usize| (!before.is_empty()).then(|| before[p % before.len()]);
        match a {
            Act::Start { len, index } => {
                let songs = (0..len).map(|i| song(format!("c{}", i % 3))).collect();
                let ok = self.q.start(songs, index);
                ensure(ok == (index < len), "start-result", || {
                    format!("start({len}, {index}) returned {ok}")
                })?;
                let after = ids(&self.q);
                if ok {
                    ensure(
                        self.q.context_index() == Some(index),
                        "start-current",
                        || {
                            format!(
                                "current context index {:?}, want {index}",
                                self.q.context_index()
                            )
                        },
                    )?;
                    ensure(
                        after.len() >= manual && after[..manual] == before[..manual],
                        "start-keeps-manual",
                        || format!("manual prefix {:?} became {:?}", &before[..manual], after),
                    )?;
                } else {
                    ensure(
                        after == before && cur(&self.q) == current,
                        "start-rejected-unchanged",
                        || format!("{before:?} -> {after:?}"),
                    )?;
                }
                Ok(json!({ "ok": ok }))
            }
            Act::Add { next, .. } | Act::Reserve { next } => {
                let (count, reserved) = match a {
                    Act::Add { count, .. } => {
                        let songs = self.new_songs(count);
                        self.q.add(songs, next);
                        (count, None)
                    }
                    _ => {
                        let token = self.q.reserve("album".into(), "Album".into(), next);
                        self.tokens.push(token);
                        (1, Some(token))
                    }
                };
                let after = ids(&self.q);
                let added: Vec<u64> = after
                    .iter()
                    .copied()
                    .filter(|id| !before.contains(id))
                    .collect();
                let rest: Vec<u64> = after
                    .iter()
                    .copied()
                    .filter(|id| before.contains(id))
                    .collect();
                ensure(added.len() == count, "add-count", || {
                    format!("added {added:?}, want {count}")
                })?;
                if let Some(token) = reserved {
                    ensure(added == [token], "reserve-token", || {
                        format!("added {added:?}, token {token}")
                    })?;
                }
                let at = if next { 0 } else { manual };
                ensure(
                    count == 0 || after.get(at..at + count) == Some(&added[..]),
                    "add-position",
                    || {
                        format!(
                            "added {added:?} should be at {at} (next={next}) in {after:?}; before {before:?}"
                        )
                    },
                )?;
                ensure(
                    keeps(&before, &rest, if rep { preview } else { 0 }),
                    "add-keeps-order",
                    || format!("{before:?} -> {after:?}"),
                )?;
                ensure(cur(&self.q) == current, "add-keeps-current", || {
                    String::new()
                })?;
                Ok(json!({ "added": added }))
            }
            Act::Resolve { pick, count } => {
                if self.tokens.is_empty() {
                    return Ok(Value::Null);
                }
                let token = self.tokens[pick % self.tokens.len()];
                let at = self
                    .q
                    .upcoming()
                    .iter()
                    .position(|e| e.id == token && e.pending());
                let songs = self.new_songs(count);
                let ok = self.q.resolve(token, songs);
                let after = ids(&self.q);
                ensure(ok == at.is_some(), "resolve-result", || {
                    format!("resolve({token}) = {ok}, pending at {at:?}")
                })?;
                if let Some(at) = at {
                    ensure(
                        after.len() >= at && after[..at] == before[..at],
                        "resolve-keeps-prefix",
                        || format!("{before:?} -> {after:?}"),
                    )?;
                    if count > 0 {
                        ensure(after.get(at) == Some(&token), "resolve-inherits-id", || {
                            format!("{token} at {at}: {after:?}")
                        })?;
                    }
                    ensure(
                        !self
                            .q
                            .upcoming()
                            .iter()
                            .any(|e| e.id == token && e.pending()),
                        "resolve-clears-pending",
                        String::new,
                    )?;
                } else {
                    ensure(after == before, "stale-resolve-unchanged", || {
                        format!("{before:?} -> {after:?}")
                    })?;
                }
                ensure(
                    cur(&self.q) == current,
                    "resolve-keeps-current",
                    String::new,
                )?;
                Ok(json!({ "ok": ok }))
            }
            Act::Advance => {
                let head_pending = self.q.upcoming().front().map(|e| e.pending());
                let r = self.q.advance();
                match r {
                    Advance::Ready => ensure(
                        head_pending == Some(false) && cur(&self.q) == before.first().copied(),
                        "next-pops-head",
                        || format!("current {:?}, head was {:?}", cur(&self.q), before.first()),
                    )?,
                    Advance::Pending => ensure(
                        head_pending == Some(true)
                            && ids(&self.q) == before
                            && cur(&self.q) == current,
                        "next-waits-for-album",
                        String::new,
                    )?,
                    Advance::Empty => {
                        ensure(before.is_empty(), "next-empty", || format!("{before:?}"))?
                    }
                }
                Ok(json!(format!("{r:?}")))
            }
            Act::Previous => {
                let ok = self.q.previous();
                if ok {
                    if let Some(current) = current {
                        ensure(
                            ids(&self.q).contains(&current),
                            "previous-requeues-current",
                            || format!("{current} missing from {:?}", ids(&self.q)),
                        )?;
                    }
                } else {
                    ensure(
                        ids(&self.q) == before && cur(&self.q) == current,
                        "previous-noop",
                        String::new,
                    )?;
                }
                Ok(json!(ok))
            }
            Act::Play { pick: p } => {
                let Some(id) = pick(p) else {
                    ensure(self.q.play(0).is_none(), "play-missing", String::new)?;
                    return Ok(Value::Null);
                };
                let r = self.q.play(id);
                match r {
                    Some(Advance::Ready) => {
                        ensure(cur(&self.q) == Some(id), "play-becomes-current", || {
                            format!("played {id}, current {:?}", cur(&self.q))
                        })?
                    }
                    Some(Advance::Pending) => ensure(
                        self.q.upcoming().front().map(|e| e.id) == Some(id),
                        "play-pending-head",
                        String::new,
                    )?,
                    other => {
                        return Err(format!("play-result: play({id}) = {other:?}"));
                    }
                }
                Ok(json!(format!("{r:?}")))
            }
            Act::Remove { pick: p } => {
                let Some(id) = pick(p) else {
                    return Ok(Value::Null);
                };
                let ok = self.q.remove(id);
                let after = ids(&self.q);
                let want: Vec<u64> = before.iter().copied().filter(|&x| x != id).collect();
                ensure(ok, "remove-result", String::new)?;
                ensure(
                    after.len() >= want.len() && after[..want.len()] == want[..],
                    "remove-only-that",
                    || format!("remove {id}: {before:?} -> {after:?}"),
                )?;
                ensure(cur(&self.q) == current, "remove-keeps-current", String::new)?;
                Ok(json!(ok))
            }
            Act::Move { pick: p, up } => {
                let Some(id) = pick(p) else {
                    return Ok(Value::Null);
                };
                let delta = if up { -1 } else { 1 };
                let can = self.q.can_move(id, delta);
                let ok = self.q.move_by(id, delta);
                ensure(can == ok, "can-move-agrees", String::new)?;
                let after = ids(&self.q);
                if ok {
                    let at = before.iter().position(|&x| x == id).unwrap();
                    let to = at.checked_add_signed(delta).unwrap();
                    let mut want = before.clone();
                    want.swap(at, to);
                    ensure(after == want, "move-swaps", || {
                        format!("{before:?} -> {after:?}")
                    })?;
                } else {
                    ensure(after == before, "move-rejected-unchanged", String::new)?;
                }
                Ok(json!(ok))
            }
            Act::Clear => {
                self.q.clear_manual();
                ensure(cur(&self.q) == current, "clear-keeps-current", String::new)?;
                if !self.q.context().is_empty() {
                    ensure(
                        self.q
                            .upcoming()
                            .iter()
                            .all(|e| !e.manual() && !e.automatic()),
                        "clear-removes-additions",
                        || format!("{:?}", self.q.upcoming()),
                    )?;
                }
                Ok(Value::Null)
            }
            Act::AddAutomatic => {
                let auto = self.q.automatic_len();
                let s = self.new_songs(1).remove(0);
                let ok = self.q.add_automatic(s);
                ensure(ok == (!rep && auto == 0), "add-automatic-result", || {
                    format!("ok={ok} repeat={rep} automatic={auto}")
                })?;
                Ok(json!(ok))
            }
            Act::ClearAutomatic => {
                let auto = self.q.automatic_len();
                self.q.clear_automatic();
                ensure(
                    ids(&self.q) == before[..before.len() - auto],
                    "clear-automatic",
                    String::new,
                )?;
                Ok(Value::Null)
            }
            Act::RepeatAll { on } => {
                self.q.set_repeat_all(on);
                ensure(cur(&self.q) == current, "repeat-keeps-current", String::new)?;
                if on {
                    ensure(
                        self.q.automatic_len() == 0,
                        "repeat-drops-autoplay",
                        String::new,
                    )?;
                } else if rep {
                    ensure(
                        ids(&self.q) == before[..before.len() - preview],
                        "repeat-off-drops-preview",
                        || format!("{before:?} -> {:?}", ids(&self.q)),
                    )?;
                }
                Ok(Value::Null)
            }
            Act::Shuffle { on, seed } => {
                let auto = self.q.automatic_len();
                // set_shuffle with a seeded generator instead of the thread's.
                if self.q.shuffle != on {
                    self.q.shuffle = on;
                    self.q
                        .order_with(&mut rand::rngs::StdRng::seed_from_u64(seed));
                }
                let after = ids(&self.q);
                let (mut a, mut b) = (before.clone(), after.clone());
                a.sort();
                b.sort();
                ensure(a == b, "shuffle-keeps-occurrences", || {
                    format!("{before:?} -> {after:?}")
                })?;
                ensure(
                    after[..manual] == before[..manual],
                    "shuffle-keeps-manual",
                    String::new,
                )?;
                ensure(
                    after[after.len() - auto..] == before[before.len() - auto..],
                    "shuffle-keeps-autoplay",
                    String::new,
                )?;
                Ok(Value::Null)
            }
        }
    }

    /// Invariants that hold after every step.
    fn invariants(&self) -> Result<(), String> {
        let q = &self.q;
        let s = q.snapshot();
        let full = snap(q);
        ensure(s.valid(), "checkpoint-valid", || {
            format!("Snapshot::valid() rejects the live queue: {}", snap(q))
        })?;
        if q.current().is_some() {
            let json = serde_json::to_vec(&s).unwrap();
            let saved: Snapshot = serde_json::from_slice(&json).unwrap();
            let mut songs = HashMap::new();
            for e in q.current().into_iter().chain(q.upcoming()) {
                if let Some(s) = q.song(e) {
                    songs.insert(s.id.clone(), s.clone());
                }
            }
            for s in q.context() {
                songs.insert(s.id.clone(), s.clone());
            }
            // History songs must be restorable too.
            for id in full["manual"].as_array().unwrap() {
                let id = id.as_str().unwrap().to_owned();
                songs.entry(id.clone()).or_insert_with(|| song(id));
            }
            let (restored, _) = saved.restore(&songs);
            let again = snap(&restored);
            ensure(again == full, "checkpoint-roundtrip", || {
                format!("saved {full}\nrestored {again}")
            })?;
        }
        let mut seen = HashSet::new();
        ensure(
            q.current()
                .into_iter()
                .chain(q.upcoming())
                .all(|e| seen.insert(e.id)),
            "unique-occurrences",
            String::new,
        )?;
        Ok(())
    }
}

#[tear_pbt::test]
fn queue_sequences_keep_the_documented_rules() {
    property(r#gen::vec(Act::arbitrary(), 0..=25), |_cx, acts| {
        let mut app = App {
            q: Queue::default(),
            tokens: Vec::new(),
            songs: 0,
        };
        for (step, act) in acts.iter().enumerate() {
            let result = app.apply(act.clone()).and_then(|_| app.invariants());
            if let Err(e) = result {
                prop_assert!(false, "step {step} {act:?}: {e}");
            }
        }
    })
    .check();
}
