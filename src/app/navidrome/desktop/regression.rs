//! Interaction coverage moved from the retired renderer onto the shipping Rune views.
use super::tests::runtime;
use super::*;
use crate::{
    model::Loadable,
    navidrome::api::{Album, Collection, Song},
};
use rune::Runtime;

/// Lands what the last frame started, as a frame of real time would: a menu's entrance fade
/// and a removed row's exit. A press on a control still at zero entrance opacity finds no
/// hit target, and an exiting row still shows in `elements()` until its exit lands.
fn settle(rt: &mut Runtime<State>) {
    rt.settle_all();
    rt.frame(0.);
}

fn click_label(rt: &mut Runtime<State>, name: &str, occurrence: usize) {
    rt.frame(0.);
    settle(rt);
    let element = rt
        .elements()
        .into_iter()
        .filter(|e| e.label.as_deref() == Some(name))
        .nth(occurrence)
        .unwrap_or_else(|| panic!("missing {name} occurrence {occurrence}"));
    let [x, y, w, h] = element.rect;
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
    rt.frame(0.);
    settle(rt);
}

#[test]
fn mounted_artwork_keeps_its_resolution_and_releases_it_after_navigation() {
    fn pressure(rt: &mut Runtime<State>) {
        for index in 0..32 {
            rt.state.window.covers.borrow_mut().insert(
                format!("pressure-{index}"),
                Cover {
                    image: image::RgbaImage::new(600, 600),
                    preview: image::RgbaImage::new(64, 64),
                    bytes: Arc::from([]),
                    color: None,
                },
            );
        }
    }
    let mut rt = runtime("albums", "restored");
    let image = |rt: &Runtime<State>, size| rt.state.cover_image("alb0", size).1.unwrap();
    let player = format!("{:?}", image(&rt, CoverSize::Thumbnail));
    let grid = format!("{:?}", image(&rt, CoverSize::Sleeve));
    pressure(&mut rt);
    assert_eq!(format!("{:?}", image(&rt, CoverSize::Thumbnail)), player);
    assert_eq!(format!("{:?}", image(&rt, CoverSize::Sleeve)), grid);
    assert_eq!(image(&rt, CoverSize::Detail).size(), (64, 64));

    rt.update(|s, _| {
        s.app.presentation.settings.sidebar_visible = false;
        s.app.presentation.open(Page::Settings);
    });
    rt.frame(0.);
    rt.settle_all();
    pressure(&mut rt);
    assert_eq!(format!("{:?}", image(&rt, CoverSize::Thumbnail)), player);
    assert_eq!(image(&rt, CoverSize::Sleeve).size(), (64, 64));

    rt.update(|s, _| {
        s.app.album = Some(crate::demo::album(0));
        s.app
            .presentation
            .open(Page::Album(super::super::encode("alb0")));
        s.sync_tracks();
        s.window.covers.borrow_mut().insert(
            presentation::artwork_uri(s.app.session, "alb0", CoverSize::Detail),
            Cover {
                image: image::RgbaImage::new(600, 600),
                preview: image::RgbaImage::new(64, 64),
                bytes: Arc::from([]),
                color: None,
            },
        );
    });
    rt.frame(0.);
    rt.settle_all();
    pressure(&mut rt);
    assert_eq!(image(&rt, CoverSize::Detail).size(), (600, 600));

    rt.update(|s, _| {
        s.app.presentation.open(Page::Settings);
        s.app.presentation.settings.sidebar_visible = true;
        s.app.presentation.settings.art_expanded = true;
    });
    rt.frame(0.);
    rt.settle_all();
    pressure(&mut rt);
    assert_eq!(image(&rt, CoverSize::Detail).size(), (600, 600));
    rt.update(|s, _| s.app.presentation.settings.art_expanded = false);
    rt.frame(0.);
    rt.settle_all();
    pressure(&mut rt);
    assert_eq!(image(&rt, CoverSize::Detail).size(), (64, 64));
}

#[test]
fn library_options_switch_views_and_restore_the_hidden_sidebar() {
    let click = rune::accesskit::Action::Click;
    for flags in ["restored", "restored,light"] {
        let mut rt = runtime("home", flags);
        rt.set_viewport((760., 800.), 2.);
        rt.frame(0.);
        rt.settle_all();
        let width = rt.state.app.presentation.settings.sidebar_width;
        let song = rt.state.app.transport.song().unwrap().id.clone();
        for (key, grid) in [("library-grid", true), ("library-list", false)] {
            assert!(rt.accessibility_action("library-options", click, None));
            rt.frame(0.);
            rt.settle_all();
            assert!(rt.accessibility_action(key, click, None));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(rt.state.app.presentation.settings.sidebar_grid, grid);
            assert!(rt.state.menu.is_none());
            assert_eq!(rt.state.app.presentation.page(), &Page::Home);
            assert_eq!(rt.state.app.transport.song().unwrap().id, song);
        }
        assert!(rt.accessibility_action("library-options", click, None));
        rt.frame(0.);
        rt.settle_all();
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.state.menu.is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("library-options") && e.focused)
        );

        assert!(rt.accessibility_action("library-options", click, None));
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.accessibility_action("library-hide", click, None));
        rt.frame(0.);
        rt.settle_all();
        assert!(!rt.state.app.presentation.settings.sidebar_visible);
        assert!(rt.state.menu.is_none());
        click_label(&mut rt, "Show sidebar", 0);
        assert!(rt.state.app.presentation.settings.sidebar_visible);
        assert_eq!(rt.state.app.presentation.settings.sidebar_width, width);
        assert!(rt.accessibility_action(
            "resize-sidebar",
            rune::accesskit::Action::Increment,
            None
        ));
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(
            rt.state.app.presentation.settings.sidebar_width,
            width + 10.
        );
    }
}

#[test]
fn library_search_filters_and_clears_without_moving_primary_navigation() {
    let click = rune::accesskit::Action::Click;
    let mut rt = runtime("home", "restored");
    let nav = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("nav-")))
            .map(|e| (e.key, e.rect))
            .collect::<Vec<_>>()
    };
    let before = nav(&rt);
    assert_eq!(before.len(), 4);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.role == "button" && e.label.as_deref() == Some("Albums"))
    );
    assert!(rt.accessibility_action("library-search", click, None));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.library_search && rt.state.library_filter.focused);
    rt.update(|s, _| s.library_filter.replace_text("bOnObO"));
    rt.frame(0.);
    rt.settle_all();
    let shelf = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.key.filter(|key| key.starts_with("shelf-")))
            .collect::<Vec<_>>()
    };
    assert_eq!(shelf(&rt), ["shelf-album-alb0"]);
    rt.update(|s, _| s.library_filter.replace_text("no matching album"));
    rt.frame(0.);
    rt.settle_all();
    assert!(shelf(&rt).is_empty());
    assert!(rt.accessibility_action("clear-library-filter", click, None));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.library_filter.text.is_empty() && rt.state.library_filter.focused);
    assert!(shelf(&rt).len() > 1);
    rt.update(|s, _| s.library_filter.replace_text("Bonobo"));
    assert!(rt.accessibility_action("library-search", click, None));
    rt.frame(0.);
    settle(&mut rt);
    assert!(!rt.state.library_search);
    assert!(rt.state.library_filter.text.is_empty());
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("library-filter"))
    );
    assert_eq!(nav(&rt), before);
}

#[test]
fn library_sort_controls_fit_narrow_and_normal_sidebars() {
    use crate::settings::{LibraryShelf, LibrarySort};
    let click = rune::accesskit::Action::Click;
    for (viewport, sidebar) in [(760., 210.), (1280., 378.)] {
        for flags in ["restored", "restored,light"] {
            let mut rt = runtime("home", flags);
            rt.set_viewport((viewport, 800.), 2.);
            rt.update(|s, _| s.app.presentation.settings.sidebar_width = sidebar);
            for (name, sort) in [
                ("Name", LibrarySort::Name),
                ("Recently played", LibrarySort::RecentlyPlayed),
                ("Recently added", LibrarySort::RecentlyAdded),
                ("Library order", LibrarySort::Library),
            ] {
                rt.frame(0.);
                rt.settle_all();
                assert!(rt.accessibility_action("sort", click, None));
                click_label(&mut rt, name, 0);
                assert_eq!(
                    rt.state
                        .app
                        .presentation
                        .settings
                        .library_sort
                        .get(&LibraryShelf::Albums),
                    Some(&sort)
                );
                let elements = rt.elements();
                let rect = |key| {
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap()
                        .rect
                };
                let [x, _, width, _] = rect("sort");
                let [label_x, _, label_width, _] = rect("library-content");
                assert!(
                    x >= label_x + label_width,
                    "sort overlaps Albums at {sidebar}"
                );
                assert!(
                    x + width <= sidebar - 12.,
                    "sort overflows sidebar at {sidebar}"
                );
                assert_eq!(
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some("sort"))
                        .unwrap()
                        .label
                        .as_deref(),
                    Some(name)
                );
            }
        }
    }
}

#[test]
fn library_content_cycles_by_click_and_keyboard_without_changing_page_or_search() {
    use crate::settings::LibraryContent;
    let click = rune::accesskit::Action::Click;
    let mut rt = runtime("home", "restored,library-filtered");
    let playing = rt.state.app.transport.song().unwrap().id.clone();
    let rows = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.key.filter(|key| key.starts_with("shelf-")))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&rt), ["shelf-album-alb0"]);
    assert!(rt.accessibility_action("library-content", click, None));
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(
        rt.state.app.presentation.settings.library_content,
        LibraryContent::Playlists
    );
    assert_eq!(rows(&rt), ["shelf-playlist-list1"]);
    assert!(rt.accessibility_action("library-content", rune::accesskit::Action::Focus, None));
    rt.frame(0.);
    rt.settle_all();
    rt.key(rune::KeyEvent {
        key: rune::Key::Text(" ".into()),
        mods: Default::default(),
    });
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(
        rt.state.app.presentation.settings.library_content,
        LibraryContent::All
    );
    assert_eq!(rows(&rt), ["shelf-playlist-list1", "shelf-album-alb0"]);
    assert!(rt.accessibility_action("library-content", click, None));
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(
        rt.state.app.presentation.settings.library_content,
        LibraryContent::Albums
    );
    assert_eq!(rows(&rt), ["shelf-album-alb0"]);
    assert_eq!(rt.state.library_filter.text, "Bonobo");
    assert_eq!(rt.state.app.presentation.page(), &Page::Home);
    assert_eq!(rt.state.app.transport.song().unwrap().id, playing);
    assert!(rt.state.app.transport.paused);
}

#[test]
fn library_mixed_rows_keep_duplicate_names_and_cross_type_ids_distinct() {
    use crate::settings::{LibraryContent, LibrarySort};
    let click = rune::accesskit::Action::Click;
    for grid in [false, true] {
        let mut rt = runtime("home", "restored,library-all");
        rt.set_viewport((1280., 1600.), 2.);
        rt.update(|s, _| {
            s.app.presentation.settings.sidebar_grid = grid;
            s.app.presentation.settings.sidebar_width = 378.;
            let list = s
                .app
                .presentation
                .navidrome_playlists
                .list
                .get_mut()
                .unwrap();
            list[0].id = "alb0".into();
            list[0].name = s.app.albums[0].name.clone();
            s.app.preferences.home_history.collections = [
                super::super::home::Kind::Playlist,
                super::super::home::Kind::Album,
            ]
            .into_iter()
            .map(|kind| super::super::home::Entry {
                kind,
                id: "alb0".into(),
                name: s.app.albums[0].name.clone(),
                by: String::new(),
                cover: None,
            })
            .collect();
        });
        rt.frame(0.);
        rt.settle_all();
        let elements = rt.elements();
        for key in [
            "library-album-alb0",
            "library-playlist-alb0",
            "library-playlist-list2",
        ] {
            assert!(
                elements.iter().any(|e| e.key.as_deref() == Some(key)),
                "missing {key}"
            );
        }
        assert!(rt.accessibility_action("sort", click, None));
        rt.frame(0.);
        rt.settle_all();
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.role == "menuitem" && e.label.as_deref() == Some("Recently added"))
        );
        click_label(&mut rt, "Recently played", 0);
        assert_eq!(
            rt.state
                .app
                .presentation
                .settings
                .library_sort
                .get(&LibraryContent::All.shelf()),
            Some(&LibrarySort::RecentlyPlayed)
        );
        let elements = rt.elements();
        let position = |key| {
            let [x, y, _, _] = elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .rect;
            (y as i32, x as i32)
        };
        assert!(position("library-playlist-alb0") < position("library-album-alb0"));
        assert!(rt.accessibility_action("library-playlist-alb0", click, None));
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(
            rt.state.app.presentation.page(),
            &Page::Playlist(super::super::encode("alb0"))
        );
        assert_eq!(
            rt.state.app.presentation.settings.library_content,
            LibraryContent::All
        );
        assert!(rt.state.app.transport.paused);
        assert!(rt.accessibility_action("library-album-alb0", click, None));
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(
            rt.state.app.presentation.page(),
            &Page::Album(super::super::encode("alb0"))
        );
        assert!(rt.state.app.transport.paused);
    }
}

#[test]
fn library_playlists_keep_cached_rows_during_loading_and_error_and_support_retry() {
    let mut rt = runtime("home", "restored,library-playlists");
    let has = |rt: &Runtime<State>, key: &str| {
        rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
    };
    rt.update(|s, _| s.app.presentation.navidrome_playlists.refreshing = true);
    rt.frame(0.);
    rt.settle_all();
    assert!(has(&rt, "shelf-playlists-loading"));
    assert!(has(&rt, "library-playlist-list0"));
    rt.update(|s, _| {
        s.app.presentation.navidrome_playlists.refreshing = false;
        s.app.presentation.navidrome_playlists.error = Some("Unavailable".into());
    });
    rt.frame(0.);
    rt.settle_all();
    assert!(has(&rt, "shelf-playlists-error"));
    assert!(has(&rt, "library-playlist-list0"));
    click_label(&mut rt, "Retry", 0);
    assert!(
        rt.state
            .app
            .presentation
            .navidrome_playlists
            .error
            .is_none()
    );
    assert!(has(&rt, "library-playlist-list0"));
    rt.update(|s, _| s.app.presentation.navidrome_playlists.list = Loadable::Loaded(Vec::new()));
    rt.frame(0.);
    rt.settle_all();
    assert!(has(&rt, "shelf-playlists-empty"));
}

#[test]
fn album_discovery_menu_preserves_local_history_and_random_back_navigation() {
    use crate::navidrome::albums::Order;
    let mut rt = runtime("albums", "restored");
    let history = rt.state.app.presentation.recent_contexts.clone();
    assert!(rt.accessibility_action("album-order", rune::accesskit::Action::Click, None));
    click_label(&mut rt, "Random selection", 0);
    assert_eq!(
        rt.state.app.presentation.page(),
        &Page::AlbumList(Order::Random)
    );
    let ids: Vec<_> = rt
        .state
        .app
        .browse
        .current()
        .unwrap()
        .albums()
        .iter()
        .map(|a| a.id.clone())
        .collect();
    rt.update(|s, tx| s.dispatch(Action::Open(Page::Settings), tx));
    rt.frame(0.);
    rt.update(|s, tx| s.dispatch(Action::Back, tx));
    rt.frame(0.);
    assert_eq!(
        ids,
        rt.state
            .app
            .browse
            .current()
            .unwrap()
            .albums()
            .iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(history, rt.state.app.presentation.recent_contexts);
    assert!(rt.state.app.transport.paused);
    assert!(rt.accessibility_action(
        "album-discovery-refresh",
        rune::accesskit::Action::Click,
        None
    ));
    rt.frame(0.);
    assert_eq!(
        rt.state.app.presentation.page(),
        &Page::AlbumList(Order::Random)
    );
    assert!(!rt.state.app.browse.current().unwrap().loading);
}

#[test]
fn album_year_controls_validate_without_changing_the_active_range() {
    use crate::navidrome::albums::Order;
    for theme in ["restored", "restored,light"] {
        let mut rt = runtime("albums:year:2010:2022", theme);
        rt.set_viewport((760., 800.), 2.);
        rt.update(|s, tx| {
            s.album_years[0].replace_text("2022");
            s.album_years[1].replace_text("2010");
            s.apply_album_years(tx);
        });
        rt.frame(0.);
        assert!(rt.state.album_year_error);
        assert_eq!(
            rt.state.app.presentation.page(),
            &Page::AlbumList(Order::Year {
                from: 2010,
                to: 2022
            })
        );
        rt.update(|s, tx| {
            s.album_years[0].replace_text("2021");
            s.album_years[1].replace_text("2021");
            s.apply_album_years(tx);
        });
        rt.frame(0.);
        assert!(!rt.state.album_year_error);
        assert_eq!(
            rt.state.app.presentation.page(),
            &Page::AlbumList(Order::Year {
                from: 2021,
                to: 2021
            })
        );
        assert!(
            rt.state
                .app
                .browse
                .current()
                .unwrap()
                .albums()
                .iter()
                .all(|a| a.year == 2021)
        );
        rt.update(|s, tx| s.dispatch(Action::Back, tx));
        rt.frame(0.);
        assert_eq!(rt.state.album_years[0].text, "2010");
        assert_eq!(rt.state.album_years[1].text, "2022");
    }
}

#[test]
fn browse_paging_preserves_playback_context_and_back_scroll() {
    let mut rt = runtime("songs", "restored");
    assert_eq!(rt.state.app.page_songs().unwrap().len(), 60);
    rt.update(|_, tx| tx.scroll_to_y("page", 1_000_000.));
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.1);
    rt.settle_all();
    assert!(
        rt.state.app.page_songs().unwrap().len() >= 120,
        "offset {}",
        rt.state.offsets[&Page::Songs].get()
    );
    let offset = rt.state.offsets[&Page::Songs].get();
    assert!(offset > 1000.);
    rt.update(|s, tx| {
        s.play_collection_row(70);
        s.dispatch(Action::Open(Page::Genres), tx);
    });
    rt.frame(0.);
    assert_eq!(rt.state.app.transport.song().unwrap().id, "browse-70");
    assert_eq!(rt.state.app.browse.playing, Some(Page::Songs));
    rt.update(|s, tx| s.dispatch(Action::Back, tx));
    rt.frame(0.);
    rt.settle_all();
    assert!((rt.state.offsets[&Page::Songs].get() - offset).abs() < 2.);
    assert_eq!(rt.state.app.transport.song().unwrap().id, "browse-70");
    let mounted = rt.elements().iter().filter(|e| e.role == "row").count();
    assert!(mounted < 60, "mounted {mounted} tracks");
}

#[test]
fn browse_genres_keep_exact_names_and_compilation_tracks_without_albums() {
    for theme in ["restored", "restored,light"] {
        let mut rt = runtime("genres", theme);
        rt.set_viewport((760., 800.), 2.);
        click_label(&mut rt, "R&B / موسيقى + 夜", 0);
        assert_eq!(
            rt.state.app.presentation.page(),
            &Page::Genre("R&B / موسيقى + 夜".into())
        );
        rt.update(|s, tx| s.dispatch(Action::Back, tx));
        click_label(&mut rt, "Compilation only", 0);
        assert!(!rt.state.app.page_songs().unwrap().is_empty());
        assert!(rt.accessibility_action("browse-tab-Albums", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.state.app.browse.current().unwrap().albums().is_empty());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("No results"))
        );
        rt.update(|s, tx| s.dispatch(Action::Open(Page::Genre("Empty genre".into())), tx));
        rt.frame(0.);
        assert!(rt.state.app.page_songs().unwrap().is_empty());
    }
}

#[test]
fn browse_retry_retains_tracks_and_song_menu_opens_its_album() {
    let mut rt = runtime("songs", "restored,error");
    assert_eq!(rt.state.app.page_songs().unwrap().len(), 60);
    rt.update(|s, _| {
        let uri = crate::navidrome::api::FavoriteKind::Song.uri(&s.app.page_songs().unwrap()[0].id);
        s.open_item_menu(ItemMenu {
            anchor: None,
            uri,
            row: Some(s.table.key(0).into()),
            at: Some([500., 200.]),
        })
    });
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.accessibility_action("go-to-album", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(matches!(rt.state.app.presentation.page(), Page::Album(_)));
    rt.update(|s, tx| {
        s.dispatch(Action::Back, tx);
        s.dispatch(Action::Browse(super::super::browse::Action::Retry), tx);
    });
    rt.frame(0.);
    assert_eq!(rt.state.app.page_songs().unwrap().len(), 120);
    assert!(rt.state.app.browse.current().unwrap().error.is_none());
}

#[test]
fn home_navigation_keeps_restored_playback_and_opens_recent_collections() {
    for theme in ["restored", "restored,light"] {
        let mut rt = runtime("home", theme);
        let current = rt.state.app.transport.queue.current().unwrap().id;
        let position = rt.state.app.transport.position;
        let recent = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("home-recent-"))
            })
            .unwrap()
            .key
            .unwrap();
        assert!(rt.accessibility_action(&recent, rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(matches!(
            rt.state.app.presentation.page(),
            Page::Playlist(_)
        ));
        click_label(&mut rt, "Home", 0);
        assert_eq!(rt.state.app.presentation.page(), &Page::Home);
        assert!(rt.state.app.transport.paused);
        assert_eq!(rt.state.app.transport.position, position);
        assert_eq!(rt.state.app.transport.queue.current().unwrap().id, current);
        click_label(&mut rt, "Discover", 0);
        assert_eq!(rt.state.app.presentation.page(), &Page::Albums);
    }
}

#[test]
fn home_artwork_loads_when_sign_in_finishes_after_cards_are_visible() {
    use crate::app::navidrome::home::{Entry, History, Kind};
    use crate::navidrome::{
        api::Client,
        test_server::{Server, response},
    };
    use std::{
        io::Cursor,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 150, 80, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let server = Server::spawn(move |request| {
        let url = reqwest::Url::parse(&format!(
            "http://localhost{}",
            request.split_whitespace().nth(1).unwrap()
        ))
        .unwrap();
        let query: HashMap<_, _> = url.query_pairs().collect();
        let id = query.get("id").unwrap().to_string();
        seen.lock()
            .unwrap()
            .push((url.path().to_owned(), id.clone()));
        if url.path() == "/rest/getArtist.view" {
            assert_eq!(id, "recent-artist");
            response("200 OK", "Content-Type: application/json\r\n", br#"{"subsonic-response":{"status":"ok","artist":{"coverArt":"portrait:/opaque"}}}"#)
        } else {
            assert_eq!(url.path(), "/rest/getCoverArt.view");
            assert_eq!(
                query["size"],
                if id == "recent-cover:/opaque" {
                    "128"
                } else {
                    "300"
                }
            );
            response("200 OK", "Content-Type: image/png\r\n", png.get_ref())
        }
    });
    let mut rt = runtime("home", "restored");
    rt.set_viewport((1280., 1200.), 2.);
    rt.update(|s, _| {
        s.app.client = None;
        s.app.preferences.home_history = History {
            collections: vec![Entry {
                kind: Kind::Album,
                id: "recent-album".into(),
                name: "Recent album".into(),
                by: "Artist".into(),
                cover: Some("recent-cover:/opaque".into()),
            }],
            artists: vec![Entry {
                kind: Kind::Artist,
                id: "recent-artist".into(),
                name: "Artist".into(),
                by: String::new(),
                cover: None,
            }],
        };
    });
    // Visibility reports are delivered on the next frame. Let them all run
    // while credential restoration is still pending, including virtual rows.
    for _ in 0..8 {
        rt.frame(0.);
        rt.settle_all();
    }
    assert!(requests.lock().unwrap().is_empty());
    let client = Client::new(
        &server.url,
        "listener",
        "dummy".into(),
        &crate::settings::ProxyConfig::Off,
    )
    .unwrap();
    rt.update(|s, _| {
        // Same session and mounted cards, as with automatic credential restoration.
        s.app.client = Some(client);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        rt.update(|s, _| {
            s.app.poll(&s.window);
        });
        rt.frame(0.);
        rt.settle_all();
        if [
            ("recent-cover:/opaque", CoverSize::Thumbnail),
            ("portrait:/opaque", CoverSize::Sleeve),
        ]
        .iter()
        .all(|(id, size)| rt.state.cover_image(id, *size).1.is_some())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "restored Home artwork never loaded: {:?}",
            requests.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        rt.state.app.preferences.home_history.artists[0]
            .cover
            .as_deref(),
        Some("portrait:/opaque")
    );
    for _ in 0..4 {
        rt.frame(0.);
        rt.settle_all();
    }
    let requests = requests.lock().unwrap();
    for id in [
        "recent-album",
        "recent-cover:/opaque",
        "recent-artist",
        "portrait:/opaque",
    ] {
        assert_eq!(
            requests
                .iter()
                .filter(|(_, requested)| requested == id)
                .count(),
            usize::from(id != "recent-album"),
            "duplicate or unnecessary request for {id}"
        );
    }
}

#[test]
fn home_expands_a_large_playlist_library_with_bounded_mounted_rows() {
    let mut rt = runtime("home", "restored");
    rt.update(|s, _| {
        s.app.presentation.navidrome_playlists.list = Loadable::Loaded(
            (0..10_000)
                .map(|i| crate::navidrome::api::NamedItem {
                    id: format!("large-{i}"),
                    name: format!("Playlist {i}"),
                    cover_art: None,
                })
                .collect(),
        );
    });
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.accessibility_action("home-expand-0", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.home_expanded[0]);
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("playlist-large-"))
        })
        .count();
    assert!(mounted > 0 && mounted < 60, "mounted {mounted} cards");
    rt.update(|_, tx| tx.scroll_to_y("page", 1_000_000.));
    rt.frame(0.);
    rt.settle_all();
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("playlist-large-9999"))
    );
}

#[test]
fn home_refresh_failure_retains_cards_and_retry_recovers() {
    let mut rt = runtime("home", "error,restored");
    assert!(
        rt.state
            .app
            .presentation
            .navidrome_playlists
            .list
            .get()
            .is_some()
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("playlist-list0"))
    );
    assert!(rt.accessibility_action(
        "home-refresh-playlists",
        rune::accesskit::Action::Click,
        None
    ));
    rt.frame(0.);
    rt.settle_all();
    assert!(
        rt.state
            .app
            .presentation
            .navidrome_playlists
            .error
            .is_none()
    );
    assert!(rt.state.app.transport.paused);
}

#[test]
fn collection_shuffle_and_repeat_controls_keep_the_playing_context_and_position() {
    use crate::player::RepeatMode;
    for theme in ["", "light"] {
        let mut rt = runtime("playlist:list0", theme);
        let context = rt.state.app.playing_album.as_ref().unwrap().id.clone();
        let occurrence = rt.state.app.transport.queue.current().unwrap().id;
        let position = rt.state.app.transport.position;
        let generation = rt.state.app.transport.generation;
        assert!(rt.accessibility_action(
            "collection-shuffle",
            rune::accesskit::Action::Click,
            None
        ));
        rt.frame(0.);
        assert!(rt.state.app.transport.queue.shuffled());
        let order: Vec<_> = rt
            .state
            .app
            .transport
            .queue
            .upcoming()
            .iter()
            .map(|e| e.id)
            .collect();
        for mode in [RepeatMode::Context, RepeatMode::Track, RepeatMode::Off] {
            assert!(rt.accessibility_action("player-repeat", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            assert_eq!(rt.state.app.transport.repeat, mode);
            assert_eq!(rt.state.app.playing_album.as_ref().unwrap().id, context);
            assert_eq!(
                rt.state.app.transport.queue.current().unwrap().id,
                occurrence
            );
            assert_eq!(rt.state.app.transport.position, position);
            assert_eq!(rt.state.app.transport.generation, generation);
            assert_eq!(
                rt.state
                    .app
                    .transport
                    .queue
                    .upcoming()
                    .iter()
                    .map(|e| e.id)
                    .collect::<Vec<_>>(),
                order
            );
        }
    }
}

#[test]
fn queue_reflows_only_while_open_and_preserves_browsing_on_close() {
    for theme in ["", "light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("albums", theme);
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            let album = |rt: &Runtime<State>| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("album-alb0"))
                    .map(|e| e.rect)
            };
            let before = album(&rt).unwrap();
            let generation = rt.state.app.transport.generation;
            assert!(rt.accessibility_action("queue-toggle", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            rt.settle_all();
            let panel = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("queue-panel"))
                .unwrap()
                .rect;
            assert!(panel[0] >= 0. && panel[0] + panel[2] <= width + 1.);
            assert_eq!(album(&rt).is_none(), width < 1060.);
            assert_eq!(rt.state.app.transport.generation, generation);
            assert!(rt.accessibility_action("queue-close", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(album(&rt).unwrap(), before);
            assert_eq!(rt.state.app.transport.generation, generation);
        }
    }
}

#[test]
fn queue_selection_follows_duplicate_occurrences_through_menu_moves_and_play() {
    use crate::app::navidrome::queue::Action as Q;
    let mut rt = runtime("albums", "queue");
    rt.update(|s, _| {
        s.app.queue_action(Q::Clear);
        let song = s.app.transport.song().unwrap().clone();
        s.app.queue_action(Q::Songs {
            songs: vec![song.clone(), song],
            next: false,
        });
        s.app.apply(super::super::Action::Pause(true));
    });
    rt.frame(0.);
    rt.settle_all();
    let id = rt.state.app.transport.queue.upcoming()[1].id;
    assert!(rt.accessibility_action(
        &format!("queue-more-{id}"),
        rune::accesskit::Action::Click,
        None
    ));
    rt.frame(0.);
    assert!(rt.accessibility_action("queue-move--1", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.queue_selected, Some(id));
    assert_eq!(rt.state.app.transport.queue.upcoming()[0].id, id);
    assert!(rt.state.app.transport.paused);
    rt.update(|s, _| s.app.apply(super::super::Action::Next));
    rt.frame(0.);
    assert_eq!(rt.state.app.transport.queue.current().unwrap().id, id);
    assert!(rt.state.app.transport.paused);
    let remaining = rt.state.app.transport.queue.upcoming()[0].id;
    assert!(rt.accessibility_action(
        &format!("queue-play-{remaining}"),
        rune::accesskit::Action::Click,
        None
    ));
    rt.frame(0.);
    assert_eq!(
        rt.state.app.transport.queue.current().unwrap().id,
        remaining
    );
    assert!(!rt.state.app.transport.paused);
}

#[test]
fn queue_virtualizes_long_lists_and_resolves_selected_pending_albums_in_place() {
    let mut rt = runtime("albums", "queue-loading");
    let token = rt.state.app.transport.queue.upcoming()[0].id;
    rt.update(|s, _| {
        s.queue_selected = Some(token);
        let song = s.app.transport.song().unwrap().clone();
        s.app
            .queue_action(crate::app::navidrome::queue::Action::Songs {
                songs: vec![song.clone(); 10_000],
                next: false,
            });
        s.app.queued_album(
            token,
            Ok(Album {
                song: vec![song],
                ..Default::default()
            }),
        );
    });
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(rt.state.queue_selected, Some(token));
    assert_eq!(rt.state.app.transport.queue.upcoming()[0].id, token);
    assert!(
        rt.elements()
            .iter()
            .filter(|e| e
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("queue-play-")))
            .count()
            < 30
    );
    let [x, y, _, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("queue-{token}")))
        .unwrap()
        .rect;
    rt.pointer_down(x + 80., y + h / 2.);
    rt.pointer_up(x + 80., y + h / 2.);
    rt.frame(0.);
    rt.key(rune::KeyEvent {
        key: rune::Key::Down,
        mods: rune::Mods::default(),
    });
    rt.frame(0.);
    assert_eq!(
        rt.state.queue_selected,
        Some(rt.state.app.transport.queue.upcoming()[1].id)
    );
}

#[test]
fn playlist_editor_uses_displayed_selection_order_and_marks_readonly_destinations() {
    for flags in ["", "light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("playlist:list0", flags);
            rt.set_viewport((width, 800.), 2.);
            rt.update(|s, tx| {
                if let Some(Collection::Playlist { songs, .. }) =
                    s.app.presentation.navidrome_search.collection.get_mut()
                {
                    *songs = [("dup", "Beta"), ("last", "Alpha"), ("dup", "Beta")]
                        .into_iter()
                        .map(|(id, title)| Song {
                            id: id.into(),
                            title: title.into(),
                            ..Default::default()
                        })
                        .collect();
                }
                s.sync_tracks();
                s.sort_collection(crate::model::SortColumn::Title);
                s.table.selection.rows = [0, 1, 2].into();
                let key = s.table.key(1).to_owned();
                s.add_to_playlists(Some(&key), tx);
            });
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(
                rt.state
                    .app
                    .presentation
                    .navidrome_playlists
                    .songs
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>(),
                ["last", "dup", "dup"]
            );
            assert!(rt.accessibility_json().to_string().contains("Read-only"));
            let destinations = rt
                .state
                .app
                .presentation
                .navidrome_playlists
                .destinations
                .get()
                .unwrap();
            assert!(!rt.state.app.playlist_destination_writable(&destinations[2]));
            assert!(rt.accessibility_action(
                "destination-list0",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            assert!(
                rt.state
                    .app
                    .presentation
                    .navidrome_playlists
                    .selected
                    .contains("list0")
            );
            assert!(rt.accessibility_action("playlist-add", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            assert_eq!(rt.state.app.presentation.navidrome_playlists.jobs.len(), 1);
        }
    }
}

#[test]
fn playlist_browser_opens_same_named_items_by_id_and_play_starts_at_the_top() {
    for flags in ["", "light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("playlists", flags);
            rt.set_viewport((width, 800.), 2.);
            let generation = rt.state.app.transport.generation;
            click_label(&mut rt, "Evening drive", 1);
            assert_eq!(
                rt.state.app.presentation.page(),
                &Page::Playlist(super::super::encode("list2"))
            );
            assert_eq!(rt.state.app.transport.generation, generation);
            assert!(rt.accessibility_action("playlist-play", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            assert_eq!(rt.state.app.transport.queue.context_index(), Some(0));
            assert!(!rt.state.app.transport.paused);
        }
    }
}

#[test]
fn playlist_browser_reuses_album_card_geometry_and_virtualizes_large_grids() {
    for theme in ["", "light"] {
        for width in [760., 1280.] {
            let mut albums = runtime("albums", theme);
            let mut playlists = runtime("playlists", theme);
            playlists.update(|s, _| {
                let list = s
                    .app
                    .presentation
                    .navidrome_playlists
                    .list
                    .get_mut()
                    .unwrap();
                list.extend((3..1000).map(|i| crate::navidrome::api::NamedItem {
                    id: format!("list{i}"),
                    name: format!("Playlist {i}"),
                    cover_art: None,
                }));
            });
            for rt in [&mut albums, &mut playlists] {
                rt.set_viewport((width, 800.), 2.);
                rt.frame(0.);
                rt.settle_all();
            }
            let rect = |rt: &Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            // Discover adds only its pill row above Albums. Card size, column
            // placement and row spacing must still match the playlist grid.
            let navigation_height = rect(&albums, "discover-tabs")[3];
            for index in 0..3 {
                let mut album = rect(&albums, &format!("album-alb{index}"));
                album[1] -= navigation_height;
                assert_eq!(album, rect(&playlists, &format!("playlist-list{index}")));
            }
            assert!(
                playlists
                    .elements()
                    .iter()
                    .filter(|e| e
                        .key
                        .as_deref()
                        .is_some_and(|key| key.starts_with("playlist-list")))
                    .count()
                    < 50
            );
            assert!(playlists.accessibility_action(
                "playlist-card-play-list1",
                rune::accesskit::Action::Click,
                None
            ));
            playlists.frame(0.);
            assert_eq!(
                playlists.state.app.playing_playlist,
                Some(super::super::encode("list1"))
            );
            assert_eq!(playlists.state.app.transport.queue.context_index(), Some(0));
        }
    }
}

#[test]
fn playlist_browser_distinguishes_loading_empty_and_failed_lists() {
    for (state, expected) in [
        ("loading", "Loading…"),
        ("empty", "No playlists"),
        ("error", "Retry"),
    ] {
        for theme in ["", ",light"] {
            let mut rt = runtime("playlists", &format!("{state}{theme}"));
            for width in [760., 1280.] {
                rt.set_viewport((width, 800.), 2.);
                rt.frame(0.);
                rt.settle_all();
                assert!(rt.accessibility_json().to_string().contains(expected));
            }
        }
    }
}

#[test]
fn playlist_uses_album_selection_sorting_and_pause_without_losing_duplicate_occurrences() {
    let mut rt = runtime("playlist:list0", "");
    rt.update(|s, _| {
        if let Some(Collection::Playlist { songs, .. }) =
            s.app.presentation.navidrome_search.collection.get_mut()
        {
            *songs = [
                ("dup", "Beta"),
                ("other", "Alpha"),
                ("dup", "Beta"),
                ("tail", "Zulu"),
            ]
            .into_iter()
            .map(|(id, title)| Song {
                id: id.into(),
                title: title.into(),
                duration: 60.,
                ..Default::default()
            })
            .collect();
        }
        s.sync_tracks();
        s.sort_collection(crate::model::SortColumn::Title);
    });
    rt.frame(0.);
    rt.settle_all();
    let generation = rt.state.app.transport.generation;
    let key = rt.state.table.key(2).to_owned();
    let element = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&key))
        .unwrap();
    let [x, y, _, h] = element.rect;
    rt.pointer_down(x + 90., y + h / 3.);
    rt.pointer_up(x + 90., y + h / 3.);
    rt.frame(0.);
    assert_eq!(rt.state.table.cursor, Some(2));
    assert_eq!(
        rt.state.app.transport.generation, generation,
        "a single click only selects"
    );
    rt.pointer_down(x + 90., y + h / 3.);
    rt.pointer_up(x + 90., y + h / 3.);
    rt.frame(0.);
    assert_eq!(rt.state.app.transport.queue.context_index(), Some(2));
    assert_eq!(rt.state.playing_row().as_deref(), Some(key.as_str()));
    assert_eq!(
        rt.state
            .app
            .transport
            .queue
            .context()
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        ["other", "dup", "dup", "tail"]
    );
    let generation = rt.state.app.transport.generation;
    assert!(rt.accessibility_action("playlist-play", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(rt.state.app.transport.paused);
    assert_eq!(rt.state.app.transport.generation, generation);
    rt.update(|s, tx| s.dispatch(Action::Next, tx));
    assert_eq!(rt.state.app.transport.song().unwrap().id, "tail");
    assert!(rt.state.app.transport.paused);
}

#[test]
fn album_and_playlist_share_header_table_and_play_control_geometry() {
    for theme in ["", "light"] {
        for width in [760., 1280.] {
            let mut album = runtime("album:alb0", theme);
            let mut playlist = runtime("playlist:list0", theme);
            album.update(|s, _| s.app.album.as_mut().unwrap().name = "Collection".into());
            playlist.update(|s, _| {
                if let Some(Collection::Playlist { name, .. }) =
                    s.app.presentation.navidrome_search.collection.get_mut()
                {
                    *name = "Collection".into();
                }
            });
            for rt in [&mut album, &mut playlist] {
                rt.set_viewport((width, 800.), 2.);
                rt.frame(0.);
                rt.settle_all();
            }
            let rect = |rt: &Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            for key in [
                "collection-art",
                "collection-title",
                "sort-Title",
                "sort-Duration",
            ] {
                assert_eq!(rect(&album, key), rect(&playlist, key), "{key} at {width}");
            }
            assert_eq!(rect(&album, "album-play"), rect(&playlist, "playlist-play"));
        }
    }
}

#[test]
fn login_fields_remain_vertical_at_both_window_sizes_and_themes() {
    for flags in ["signed-out", "signed-out,light"] {
        let mut rt = runtime("albums", flags);
        for width in [760., 1280.] {
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            let elements = rt.elements();
            let fields: Vec<_> = ["server", "user", "password"]
                .into_iter()
                .map(|key| {
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap()
                })
                .collect();
            for field in &fields {
                assert!(field.rect[0] >= 0. && field.rect[0] + field.rect[2] <= width);
            }
            assert!(fields[0].rect[1] + fields[0].rect[3] <= fields[1].rect[1]);
            assert!(fields[1].rect[1] + fields[1].rect[3] <= fields[2].rect[1]);
        }
    }
}

#[test]
fn credential_lookup_shows_the_library_without_a_login_or_empty_state_flash() {
    for flags in ["restoring", "restoring,light"] {
        let mut rt = runtime("albums", flags);
        for width in [760., 1280.] {
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            let tree = rt.accessibility_json().to_string();
            assert!(tree.contains("Albums"));
            assert!(!tree.contains("Password"));
            assert!(!tree.contains("No albums"));
        }
    }
}

#[test]
fn album_play_button_pauses_without_restarting_the_selected_song() {
    let mut rt = runtime("album:alb0", "");
    let generation = rt.state.app.transport.generation;
    let index = rt.state.app.transport.queue.context_index();
    let paused = rt.state.app.transport.paused;
    assert!(rt.accessibility_action("album-play", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.transport.generation, generation);
    assert_eq!(rt.state.app.transport.queue.context_index(), index);
    assert_ne!(rt.state.app.transport.paused, paused);
}

#[test]
fn same_named_artist_credits_navigate_by_id_without_starting_the_row() {
    let mut rt = runtime("album:alb0", "");
    rt.update(|s,_| {
        let song:Song=serde_json::from_value(serde_json::json!({"id":"duet","title":"Duet","artist":"Echo","artistId":"primary","artists":[{"id":"r:/α","name":"Echo"},{"id":"r:/β","name":"Echo"},{"name":"Guest"}]})).unwrap();
        let album=s.app.album.as_mut().unwrap();
        album.song=vec![song];
        s.sync_tracks();
    });
    let generation = rt.state.app.transport.generation;
    click_label(&mut rt, "Echo", 1);
    assert_eq!(
        rt.state.app.presentation.page(),
        &Page::Artist(super::super::encode("r:/β"))
    );
    assert_eq!(rt.state.app.transport.generation, generation);
    rt.update(|s, tx| s.dispatch(Action::Back, tx));
    click_label(&mut rt, "Echo", 0);
    assert_eq!(
        rt.state.app.presentation.page(),
        &Page::Artist(super::super::encode("r:/α"))
    );
    assert_eq!(rt.state.app.transport.generation, generation);
}

#[test]
fn playlist_scroll_and_selection_survive_back_navigation_and_reloading() {
    let mut rt = runtime("playlist:pl0", "");
    let page = rt.state.app.presentation.page().clone();
    let contents = || Collection::Playlist {
        name: "Long playlist".into(),
        cover_art: None,
        owner: None,
        writable: false,
        songs: (0..90)
            .map(|i| Song {
                id: i.to_string(),
                title: format!("Track {i}"),
                ..Default::default()
            })
            .collect(),
    };
    rt.update(|s, _| {
        s.app.demo = false;
        s.app.presentation.navidrome_search.collection = Loadable::Loaded(contents());
        s.sync_tracks();
    });
    rt.update(|s, tx| tx.scroll_into_view(s.table.key(70)));
    rt.frame(0.);
    rt.settle_all();
    let original = rt.state.offsets[&page].get();
    assert!(original > 1000.);
    rt.update(|s, tx| s.dispatch(Action::Open(Page::Settings), tx));
    rt.frame(0.);
    rt.update(|s, tx| {
        s.app.presentation.navidrome_search.collection = Loadable::Loading;
        s.dispatch(Action::Back, tx);
    });
    rt.frame(0.);
    rt.update(|s, tx| {
        s.app.presentation.navidrome_search.collection = Loadable::Loaded(contents());
        s.sync_tracks();
        if let Some(y) = s.restore_scroll.take() {
            tx.scroll_to_y("page", y);
        }
    });
    rt.frame(0.);
    rt.settle_all();
    assert!((rt.state.offsets[&page].get() - original).abs() < 1.);
}

#[test]
fn artist_filters_use_release_tags_and_sleeves_open_without_playing() {
    let mut rt = runtime("artist:art0", "details");
    rt.set_viewport((1280., 1600.), 2.);
    rt.update(|s, _| {
        let songs = s.app.albums[0].song.clone();
        let ep = Album {
            id: "ep:/β".into(),
            name: "Two Ends".into(),
            song: songs,
            song_count: 12,
            release_types: vec!["EP".into()],
            year: 2022,
            ..Default::default()
        };
        s.app.albums.push(ep.clone());
        s.app.presentation.navidrome_search.collection = Loadable::Loaded(Collection::Artist {
            name: "Library artist".into(),
            cover_art: None,
            albums: vec![
                ep,
                Album {
                    release_types: vec!["album".into()],
                    ..s.app.albums[0].clone()
                },
                Album {
                    id: "untagged".into(),
                    name: "Archive Tape".into(),
                    ..Default::default()
                },
            ],
        });
    });
    let generation = rt.state.app.transport.generation;
    click_label(&mut rt, "Singles & EPs", 0);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Archive Tape"))
    );
    click_label(&mut rt, "Two Ends", 0);
    assert_eq!(
        rt.state.app.presentation.page(),
        &Page::Album(super::super::encode("ep:/β"))
    );
    assert_eq!(rt.state.app.transport.generation, generation);
}

#[test]
fn restored_player_uses_the_existing_play_control_and_preserves_position_on_resume() {
    for theme in ["restored,queue", "restored,queue,light"] {
        let mut rt = runtime("album:alb0", theme);
        let occurrence = rt.state.app.transport.queue.current().unwrap().id;
        assert!(rt.state.app.transport.paused);
        assert_eq!(rt.state.app.transport.position, 83.0);
        assert!(rt.accessibility_action("toggle", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(!rt.state.app.transport.paused);
        assert_eq!(rt.state.app.transport.position, 83.0);
        assert_eq!(
            rt.state.app.transport.queue.current().unwrap().id,
            occurrence
        );
    }
}

#[test]
fn timed_lyrics_seek_once_keep_pause_and_manual_scroll_stops_following() {
    for flags in ["lyrics", "lyrics,light", "lyrics,restored"] {
        let mut rt = runtime("album:alb0", flags);
        for _ in 0..3 {
            rt.update(|s, tx| {
                s.poll_lyrics_view(tx);
            });
            rt.frame(0.);
            rt.settle_all();
        }
        assert!(rt.state.lyrics_view.following.get());
        let generation = rt.state.app.transport.generation;
        let paused = rt.state.app.transport.paused;
        assert!(rt.accessibility_action("lyric-8", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(rt.state.app.transport.position, 80.0);
        assert_ne!(rt.state.app.transport.generation, generation);
        assert_eq!(rt.state.app.transport.paused, paused);
        for _ in 0..2 {
            rt.update(|s, tx| {
                s.poll_lyrics_view(tx);
            });
            rt.frame(0.);
        }
        let [x, y, w, h] = rt
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("lyrics-scroll"))
            .unwrap()
            .rect;
        rt.wheel(x + w / 2., y + h / 2., 150.);
        rt.frame(0.);
        rt.settle_all();
        assert!(!rt.state.lyrics_view.following.get());
        let offset = rt.state.lyrics_view.viewport.get().offset[1];
        rt.update(|s, tx| {
            s.app.transport.position = 95.;
            s.poll_lyrics_view(tx);
        });
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(rt.state.lyrics_view.viewport.get().offset[1], offset);
        assert!(rt.accessibility_action("lyrics-follow", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.state.lyrics_view.following.get());
    }
}

#[test]
fn lyric_states_and_large_mixed_direction_text_use_the_same_native_panel() {
    for flags in [
        "lyrics-plain",
        "lyrics-loading",
        "lyrics-error",
        "lyrics-missing",
        "lyrics-instrumental",
        "lyrics-malformed",
        "lyrics-rtl",
        "lyrics-long",
        "lyrics-ambiguous",
    ] {
        let mut rt = runtime("album:alb0", flags);
        rt.update(|s, tx| {
            s.poll_lyrics_view(tx);
        });
        rt.frame(0.);
        rt.settle_all();
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("lyrics-panel"))
        );
        if flags == "lyrics-long" {
            assert!(
                rt.elements()
                    .iter()
                    .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lyric-")))
                    .count()
                    < 100
            );
        }
        assert!(rt.accessibility_action("queue-toggle", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(!rt.state.app.lyrics.enabled);
        assert!(rt.state.queue_open);
        assert!(rt.accessibility_action("lyrics-toggle", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(rt.state.app.lyrics.enabled);
        assert!(!rt.state.queue_open);
    }
}

#[test]
fn word_lyrics_follow_audible_position_through_pause_seek_and_opt_out() {
    for flags in [
        "lyrics-words,lyrics-provider,restored",
        "lyrics-words,lyrics-provider,lyrics-words-rtl,light,restored",
    ] {
        let mut rt = runtime("album:alb0", flags);
        rt.update(|s, tx| {
            s.poll_lyrics_view(tx);
        });
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(rt.state.lyric_words().collect::<Vec<_>>(), [3]);
        let bounds = |key| {
            rt.elements()
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let [_, top, _, height] = bounds("lyrics-scroll");
        let [_, line_top, _, line_height] = bounds("lyric-8");
        assert!(
            (line_top + line_height / 2. - (top + height / 2.)).abs() < 2.,
            "Follow should center a wrapped current line"
        );
        assert!(rt.state.app.transport.paused);
        assert!(rt.accessibility_action("lyric-8", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        rt.settle_all();
        assert_eq!(rt.state.lyric_words().collect::<Vec<_>>(), [0]);
        assert!(rt.state.app.transport.paused);
        let elements = rt.elements();
        assert!(
            !elements
                .iter()
                .any(|e| e.key.as_deref() == Some("lyrics-disable-provider"))
        );
        assert!(
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some("lyrics-source"))
                .is_none_or(|e| e.rect[1] >= top + height),
            "source belongs after the lyrics, offscreen initially"
        );
        rt.update(|s, tx| {
            s.pause_lyrics_follow();
            tx.scroll_to_bottom_instant("lyrics-scroll");
        });
        rt.frame(0.);
        rt.settle_all();
        let elements = rt.elements();
        let footer = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("lyrics-source"))
            .unwrap()
            .rect;
        assert!(footer[1] >= top && footer[1] + footer[3] <= top + height + 1.);
        rt.update(|s, tx| {
            s.toggle_lyrics(tx);
            s.dispatch(Action::Open(Page::Settings), tx);
        });
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.accessibility_action(
            "lyrics-provider-toggle",
            rune::accesskit::Action::Click,
            None
        ));
        rt.frame(0.);
        rt.settle_all();
        assert!(!rt.state.app.presentation.settings.lrclib_lyrics);
        assert!(matches!(
            rt.state.app.lyrics.data,
            crate::model::Loadable::NotLoaded
        ));
    }
}

#[test]
fn rating_menus_are_labelled_keyboard_controls_shared_across_views() {
    use crate::navidrome::ratings::Kind;
    for (page, flag, kind) in [
        ("album:alb0", "rating-album", Kind::Album),
        ("album:alb0", "rating-song", Kind::Song),
        ("songs", "rating-song", Kind::Song),
    ] {
        let mut rt = runtime(page, flag);
        let uri = if kind == Kind::Album {
            Kind::Album.uri(&rt.state.app.album.as_ref().unwrap().id)
        } else {
            Kind::Song.uri(&rt.state.app.page_songs().unwrap()[0].id)
        };
        assert_eq!(rt.state.app.ratings.value(&uri), Some(0));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.label.as_deref() == Some("Rate 4 out of 5"))
        );
        assert!(rt.accessibility_action("rating-4", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert_eq!(rt.state.app.ratings.value(&uri), Some(4));
        rt.update(|s, _| {
            s.open_item_menu(ItemMenu {
                uri: uri.clone(),
                row: None,
                at: Some([1270., 790.]),
                anchor: None,
            })
        });
        rt.frame(0.);
        rt.settle_all();
        for element in rt
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("rating-")))
        {
            let [x, y, w, h] = element.rect;
            assert!(
                x >= 0. && y >= 0. && x + w <= 1280. && y + h <= 800.,
                "rating menu outside the window: {:?}",
                element.rect
            );
        }
        assert!(rt.accessibility_action("rating-clear", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert_eq!(rt.state.app.ratings.value(&uri), Some(0));
    }
}

#[test]
fn scrobbling_switch_cancels_reports_and_failures_do_not_interrupt_playback() {
    let mut rt = runtime("settings", "restored,scrobble-error");
    let position = rt.state.app.transport.position;
    let paused = rt.state.app.transport.paused;
    assert!(rt.accessibility_action("scrobble-retry-1", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(rt.state.app.scrobbles.failures.is_empty());
    assert_eq!(rt.state.app.transport.position, position);
    assert_eq!(rt.state.app.transport.paused, paused);
    assert!(rt.accessibility_action("scrobbling-toggle", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(!rt.state.app.presentation.settings.scrobbling);
    assert!(rt.accessibility_action("scrobbling-toggle", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(rt.state.app.presentation.settings.scrobbling);
    let mut rt = runtime("settings", "restored,scrobble-uncertain");
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("scrobble-retry-1"))
    );
    assert!(rt.accessibility_action("scrobble-dismiss-1", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert!(rt.state.app.scrobbles.failures.is_empty());
}

#[test]
fn autoplay_controls_clear_suggestions_and_cancel_pending_reads_in_both_layouts() {
    for theme in ["dark", "light"] {
        for width in [1280., 760.] {
            let mut rt = runtime("album:alb0", &format!("restored,{theme},autoplay-added"));
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("queue-automatic-heading"))
            );
            let current = rt.state.app.transport.queue.current().unwrap().id;
            assert!(rt.accessibility_action(
                "queue-clear-automatic",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            assert_eq!(rt.state.app.transport.queue.automatic_len(), 0);
            assert_eq!(rt.state.app.transport.queue.current().unwrap().id, current);
            assert!(rt.accessibility_action(
                "autoplay-toggle",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            assert!(!rt.state.app.preferences.autoplay);
            let mut rt = runtime("album:alb0", &format!("restored,{theme},autoplay-loading"));
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            assert!(rt.state.app.autoplay.loading());
            assert!(rt.accessibility_action(
                "queue-clear-autoplay",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            assert!(!rt.state.app.autoplay.loading());
            assert!(rt.state.app.transport.paused);
        }
    }
}

#[test]
fn discover_groups_navigation_without_interrupting_playback_or_back_history() {
    for theme in ["restored", "restored,light"] {
        for width in [1280., 760.] {
            let mut rt = runtime("home", theme);
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            let current = rt.state.app.transport.queue.current().unwrap().id;
            let position = rt.state.app.transport.position;
            let nav: Vec<_> = rt
                .elements()
                .iter()
                .filter_map(|e| e.key.as_deref())
                .filter(|k| k.starts_with("nav-"))
                .map(str::to_owned)
                .collect();
            assert_eq!(
                nav,
                ["nav-Home", "nav-Playlists", "nav-Favorites", "nav-Discover"]
            );
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("discover-tabs"))
            );
            assert!(rt.accessibility_action("nav-Discover", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(rt.state.app.presentation.page(), &Page::Albums);
            for (title, target) in [
                ("Songs", Page::Songs),
                ("Artists", Page::Artists),
                ("Genres", Page::Genres),
                ("Listening stats", Page::Stats),
                ("Albums", Page::Albums),
            ] {
                for title in ["Albums", "Songs", "Artists", "Genres", "Listening stats"] {
                    let key = format!("discover-{title}");
                    let rect = rt
                        .elements()
                        .iter()
                        .find(|e| e.key.as_deref() == Some(&key))
                        .unwrap()
                        .rect;
                    assert!(
                        rect[0] >= 0. && rect[0] + rect[2] <= width + 1.,
                        "{title}: {rect:?}"
                    );
                }
                assert!(rt.accessibility_action(
                    &format!("discover-{title}"),
                    rune::accesskit::Action::Click,
                    None
                ));
                rt.frame(0.);
                rt.settle_all();
                assert_eq!(rt.state.app.presentation.page(), &target);
                assert_eq!(rt.state.app.transport.queue.current().unwrap().id, current);
                assert_eq!(rt.state.app.transport.position, position);
                assert!(rt.state.app.transport.paused);
            }
            assert!(rt.accessibility_action(
                "discover-Songs",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            rt.update(|_, tx| tx.scroll_to_y("page", 400.));
            rt.frame(0.);
            rt.settle_all();
            let offset = rt.state.offsets[&Page::Songs].get();
            rt.update(|s, tx| s.dispatch(Action::Open(Page::Genres), tx));
            rt.frame(0.);
            rt.update(|s, tx| s.dispatch(Action::Back, tx));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(rt.state.app.presentation.page(), &Page::Songs);
            assert!((rt.state.offsets[&Page::Songs].get() - offset).abs() < 2.);
            assert_eq!(
                Page::Genre("Jazz".into()).discover_root(),
                Some(Page::Genres)
            );
            assert_eq!(
                Page::GenreAlbums("Jazz".into()).discover_root(),
                Some(Page::Genres)
            );
            assert_eq!(
                Page::AlbumList(crate::navidrome::albums::Order::Random).discover_root(),
                Some(Page::Albums)
            );
            assert!(Page::Album("alb0".into()).discover_root().is_none());
            assert_eq!(Page::Artists.discover_root(), Some(Page::Artists));
            assert_eq!(Page::decode(&Page::Artists.encode()), Some(Page::Artists));
        }
    }
}

#[test]
fn discover_artists_open_their_page_without_playing_and_back_returns() {
    for theme in ["restored", "restored,light"] {
        for width in [1280., 760.] {
            let mut rt = runtime("artists", theme);
            rt.set_viewport((width, 800.), 2.);
            rt.frame(0.);
            rt.settle_all();
            let generation = rt.state.app.transport.generation;
            let list = rt.state.app.browse.current().unwrap();
            assert!(!list.more, "getArtists has no further pages");
            let names: Vec<_> = list.artists().iter().map(|a| a.name.clone()).collect();
            assert!(names.contains(&"Bonobo".to_owned()), "{names:?}");
            assert_eq!(rt.state.app.presentation.page(), &Page::Artists);
            assert!(has_key(&rt, "discover-Artists"));
            let cards: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("artist-art"))
                })
                .collect();
            assert!(!cards.is_empty());
            for card in &cards {
                let [x, _, w, _] = card.rect;
                assert!(x >= 0. && x + w <= width + 1., "{:?}", card.rect);
            }
            assert!(rt.accessibility_action("artist-art0", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(
                rt.state.app.presentation.page(),
                &Page::Artist(super::super::encode("art0"))
            );
            assert_eq!(rt.state.app.transport.generation, generation);
            rt.update(|s, tx| s.dispatch(Action::Back, tx));
            rt.frame(0.);
            rt.settle_all();
            assert_eq!(rt.state.app.presentation.page(), &Page::Artists);
            assert!(has_key(&rt, "artist-art0"));
        }
    }
}

#[test]
fn player_bar_click_leaves_the_visualizer_to_settings() {
    use crate::settings::PlayerBarVis;
    let mut rt = runtime("home", "restored");
    rt.update(|s, _| s.app.presentation.settings.player_bar_vis = PlayerBarVis::Spectrum);
    rt.frame(0.);
    rt.settle_all();
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Player bar visualizer")),
        "the player bar offers no visualizer control"
    );
    let [x, y, w, _] = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("player"))
        .unwrap()
        .rect;
    // The divider strip along the top edge has only the visualizer beneath it.
    for at in [x + w / 2., x + 4.] {
        rt.pointer_down(at, y + 0.5);
        rt.pointer_up(at, y + 0.5);
        rt.frame(0.);
        rt.settle_all();
    }
    assert_eq!(
        rt.state.app.presentation.settings.player_bar_vis,
        PlayerBarVis::Spectrum
    );
    let mut rt = runtime("settings", "restored");
    rt.set_viewport((1280., 2400.), 1.);
    click_label(&mut rt, "Waveform", 0);
    assert_eq!(
        rt.state.app.presentation.settings.player_bar_vis,
        PlayerBarVis::Waveform
    );
}

#[test]
fn streaming_quality_menu_preserves_pause_and_fits_both_settings_layouts() {
    use crate::navidrome::quality::Quality;
    for flags in ["quality,restored", "quality,restored,light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("settings", flags);
            rt.set_viewport((width, 800.), 1.);
            rt.frame(0.);
            rt.settle_all();
            let position = rt.state.app.transport.position;
            assert!(rt.state.app.transport.paused);
            assert!(rt.accessibility_action(
                "streaming-quality",
                rune::accesskit::Action::Click,
                None
            ));
            click_label(&mut rt, "MP3 · 128 kbps", 0);
            assert_eq!(
                rt.state.app.preferences.streaming_quality,
                Quality::Mp3Standard
            );
            assert!(rt.state.app.transport.paused);
            assert_eq!(rt.state.app.transport.position, position);
            assert_eq!(rt.state.menu, None);
            let picker = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("streaming-quality"))
                .unwrap();
            assert!(picker.rect[0] >= 0. && picker.rect[0] + picker.rect[2] <= width);
        }
    }
}

#[test]
fn cache_controls_keep_playback_and_match_both_settings_layouts() {
    for flags in ["cache,restored", "cache,restored,light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("settings", flags);
            rt.set_viewport((width, 800.), 1.);
            rt.frame(0.);
            rt.settle_all();
            let position = rt.state.app.transport.position;
            assert!(!rt.state.app.preferences.audio_cache.enabled);
            assert!(rt.accessibility_action(
                "audio-cache-toggle",
                rune::accesskit::Action::Click,
                None
            ));
            rt.frame(0.);
            rt.settle_all();
            assert!(rt.state.app.preferences.audio_cache.enabled);
            assert!(rt.accessibility_action(
                "audio-cache-limit",
                rune::accesskit::Action::Click,
                None
            ));
            click_label(&mut rt, "512 MiB", 0);
            assert_eq!(rt.state.app.preferences.audio_cache.limit_mib, 512);
            rt.update(|s, _| s.app.audio_cache.bytes = 1000);
            click_label(&mut rt, "Clear audio cache", 0);
            assert_eq!(rt.state.app.audio_cache.bytes, 0);
            assert!(rt.state.app.transport.paused);
            assert_eq!(rt.state.app.transport.position, position);
            let picker = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("audio-cache-limit"))
                .unwrap();
            assert!(picker.rect[0] >= 0. && picker.rect[0] + picker.rect[2] <= width);
        }
    }
}

#[test]
fn converted_stream_without_offsets_explains_disabled_seek_and_keeps_lyrics_readable() {
    let mut rt = runtime("settings", "quality,quality-no-seek,restored");
    rt.frame(0.);
    rt.settle_all();
    assert!(!rt.state.app.can_seek());
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("Seeking is unavailable"))
    }));
    let position = rt.state.app.transport.position;
    rt.update(|s, _| s.app.apply(super::super::Action::Seek(30.0)));
    assert_eq!(rt.state.app.transport.position, position);
    rt.update(|s, _| s.set_streaming_quality(crate::navidrome::quality::Quality::Original));
    assert!(rt.state.app.can_seek());
}

#[test]
fn inspector_opens_from_song_menu_and_keeps_other_tracks_separate() {
    for flags in ["restored,rating-song", "restored,rating-song,light"] {
        for width in [760., 1280.] {
            let mut rt = runtime("album:alb0", flags);
            rt.set_viewport((width, 800.), 1.);
            rt.frame(0.);
            rt.settle_all();
            click_label(&mut rt, "Track details", 0);
            assert!(rt.state.inspector.is_some());
            assert!(rt.state.favorite_menu.is_none());
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.text.as_deref() == Some("Source file"))
            );
            click_label(&mut rt, "Close", 0);
            assert!(rt.state.inspector.is_none());
        }
    }
    let mut rt = runtime("album:alb0", "restored,inspector,inspector-other");
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.app.transport.information.is_some());
    assert!(
        rt.state
            .inspector
            .as_ref()
            .unwrap()
            .playback(&rt.state.app)
            .is_none()
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Device output"))
    );
}

#[test]
fn inspector_discards_old_stream_facts_on_seek_and_account_change() {
    let mut rt = runtime("album:alb0", "restored,inspector");
    rt.frame(0.);
    rt.settle_all();
    let old = rt.state.app.transport.generation;
    let facts = rt.state.app.transport.information.clone().unwrap();
    rt.update(|s, _| s.app.apply(super::super::Action::Seek(20.0)));
    assert!(rt.state.app.transport.information.is_none());
    rt.state
        .app
        .transport
        .event(crate::navidrome::player::Event::Information {
            generation: old,
            info: facts.clone(),
        });
    assert!(rt.state.app.transport.information.is_none());
    let generation = rt.state.app.transport.generation;
    rt.state
        .app
        .transport
        .event(crate::navidrome::player::Event::Information {
            generation,
            info: facts,
        });
    assert!(
        rt.state
            .inspector
            .as_ref()
            .unwrap()
            .playback(&rt.state.app)
            .is_some()
    );
    rt.update(|s, tx| s.dispatch(Action::SignOut, tx));
    assert!(rt.state.inspector.is_none());
}

#[test]
fn inspector_scrolls_to_device_facts_and_escape_dismisses_without_changing_playback() {
    for flags in [
        "restored,inspector",
        "restored,inspector,light,inspector-mp3",
    ] {
        let mut rt = runtime("album:alb0", flags);
        rt.set_viewport((760., 800.), 1.);
        rt.frame(0.);
        rt.settle_all();
        let generation = rt.state.app.transport.generation;
        rt.update(|_, tx| tx.scroll_to_bottom_instant("track-details-scroll"));
        rt.frame(0.);
        rt.settle_all();
        let field = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("Device output"))
            .unwrap();
        assert!(field.rect[1] > 0. && field.rect[1] + field.rect[3] < 800.);
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.);
        assert!(rt.state.inspector.is_none());
        assert_eq!(rt.state.app.transport.generation, generation);
        assert!(rt.state.app.transport.paused);
    }
}

#[test]
fn downloads_keep_four_destinations_and_reuse_collection_playback() {
    for flags in ["restored,downloads", "restored,downloads,light"] {
        let mut rt = runtime("home", flags);
        rt.set_viewport((760., 800.), 2.);
        rt.frame(0.);
        rt.settle_all();
        assert!(rt.accessibility_action(
            "home-downloads-manage",
            rune::accesskit::Action::Click,
            None
        ));
        rt.frame(0.);
        assert_eq!(rt.state.app.presentation.page(), &Page::Downloads);
        let key = format!(
            "download-open-{}",
            crate::navidrome::downloads::Kind::Album.key("alb0")
        );
        assert!(rt.accessibility_action(&key, rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(matches!(
            rt.state.app.presentation.page(),
            Page::Download(_)
        ));
        assert_eq!(rt.state.app.page_songs().unwrap().len(), 12);
        assert!(rt.accessibility_action("download-play", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert_eq!(rt.state.app.transport.song().unwrap().id, "trk0");
        assert!(!rt.state.app.transport.paused);
        let playing = rt.state.app.transport.song().unwrap().id.clone();
        assert!(rt.accessibility_action("download-remove", rune::accesskit::Action::Click, None));
        rt.frame(0.);
        assert!(rt.state.app.page_songs().unwrap().is_empty());
        assert_eq!(rt.state.app.transport.song().unwrap().id, playing);
    }
}

#[test]
fn offline_home_and_empty_downloads_offer_manage_and_reconnect() {
    let mut rt = runtime("home", "restored,downloads-empty,downloads-offline");
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.app.offline());
    assert!(rt.accessibility_action(
        "home-downloads-manage",
        rune::accesskit::Action::Click,
        None
    ));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &Page::Downloads);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("downloads-reconnect"))
    );
}

#[test]
fn exclusion_menus_and_settings_work_for_songs_albums_and_artists_in_both_themes() {
    use crate::navidrome::api::FavoriteKind;
    for theme in ["restored", "restored,light"] {
        for width in [760., 1280.] {
            for (page, flags, kind, id, name) in [
                (
                    "album:0",
                    "rating-song",
                    FavoriteKind::Song,
                    "trk0",
                    "Rosewood",
                ),
                (
                    "album:0",
                    "rating-album",
                    FavoriteKind::Album,
                    "alb0",
                    "Fragments",
                ),
                (
                    "artist:art2",
                    "exclusions-artist-menu",
                    FavoriteKind::Artist,
                    "art2",
                    "Nils Frahm",
                ),
            ] {
                let mut rt = runtime(page, &format!("{theme},{flags}"));
                rt.set_viewport((width, 800.), 1.);
                rt.frame(0.);
                rt.settle_all();
                let position = rt.state.app.transport.position;
                let uri = kind.uri(id);
                assert_eq!(rt.state.app.autoplay_excluded(&uri), Some(false));
                click_label(&mut rt, "Exclude from autoplay", 0);
                assert_eq!(rt.state.app.autoplay_excluded(&uri), Some(true));
                assert!(rt.state.favorite_menu.is_none() && rt.state.menu.is_none());
                rt.update(|s, _| {
                    s.open_item_menu(ItemMenu {
                        uri: uri.clone(),
                        row: None,
                        anchor: None,
                        at: Some([300., 200.]),
                    })
                });
                rt.frame(0.);
                rt.settle_all();
                assert!(
                    rt.elements()
                        .iter()
                        .any(|e| e.label.as_deref() == Some("Include in autoplay"))
                );
                rt.update(|s, tx| {
                    s.dispatch(Action::Open(Page::Settings), tx);
                    s.filter = TextEdit::new("Excluded from autoplay");
                });
                rt.frame(0.);
                rt.settle_all();
                assert!(rt.state.app.autoplay_exclusions().unwrap().entries().any(
                    |(k, saved_id, saved_name)| k == kind && saved_id == id && saved_name == name
                ));
                assert!(
                    rt.elements()
                        .iter()
                        .any(|e| e.key.as_deref() == Some(&format!("exclusion-{uri}")))
                );
                click_label(&mut rt, "Include in autoplay", 0);
                assert_eq!(rt.state.app.autoplay_excluded(&uri), Some(false));
                assert_eq!(rt.state.app.transport.position, position);
                assert!(rt.state.app.transport.paused);
            }
        }
    }
}
#[test]
fn exclusion_settings_keep_the_rendered_list_bounded_and_reveal_later_rows() {
    let mut rt = runtime("settings", "restored,exclusions,exclusions-many");
    let rows = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("exclusion-navidrome:"))
            })
            .count()
    };
    assert_eq!(rows(&rt), 8);
    assert!(rt.accessibility_action("exclusions-next", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    settle(&mut rt);
    assert_eq!(rows(&rt), 8);
    assert_eq!(rt.state.exclusions_page, 1);
    click_label(&mut rt, "Include in autoplay", 0);
    assert_eq!(rows(&rt), 8);
}

#[test]
fn artist_header_right_click_opens_the_shared_exclusion_menu() {
    let mut rt = runtime("artist:art2", "restored");
    let [x, y, w, h] = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("artist-header"))
        .unwrap()
        .rect;
    rt.secondary_down(x + w / 2., y + h / 2.);
    rt.secondary_up(x + w / 2., y + h / 2.);
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.favorite_menu.is_some());
    click_label(&mut rt, "Exclude from autoplay", 0);
    assert_eq!(
        rt.state
            .app
            .autoplay_excluded(&crate::navidrome::api::FavoriteKind::Artist.uri("art2")),
        Some(true)
    );
}

#[test]
fn right_click_beside_an_open_item_menu_dismisses_it() {
    let mut rt = runtime("album:alb0", "restored");
    let point = |rt: &Runtime<State>, key: &str| {
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing row {key}"))
            .rect;
        (x + w / 2., y + h / 2.)
    };
    let first = rt.state.table.key(0).to_owned();
    let second = rt.state.table.key(1).to_owned();
    let right_click = |rt: &mut Runtime<State>, at: (f32, f32)| {
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        settle(rt);
    };
    let first_at = point(&rt, &first);
    right_click(&mut rt, first_at);
    assert_eq!(
        rt.state
            .favorite_menu
            .as_ref()
            .and_then(|m| m.row.as_deref()),
        Some(first.as_str())
    );
    // A secondary press outside the open menu dismisses it on every platform. On Windows the
    // press is then reposted, opening the row under it, so respect Chrome's per-OS policy.
    let beside = point(&rt, &second);
    right_click(&mut rt, beside);
    if cfg!(windows) {
        assert_eq!(
            rt.state
                .favorite_menu
                .as_ref()
                .and_then(|m| m.row.as_deref()),
            Some(second.as_str())
        );
    } else {
        assert!(rt.state.favorite_menu.is_none());
        right_click(&mut rt, beside);
        assert_eq!(
            rt.state
                .favorite_menu
                .as_ref()
                .and_then(|m| m.row.as_deref()),
            Some(second.as_str())
        );
    }
    // A primary click elsewhere dismisses the open menu too.
    rt.pointer_down(beside.0, beside.1);
    rt.pointer_up(beside.0, beside.1);
    settle(&mut rt);
    assert!(rt.state.favorite_menu.is_none());
}

fn secondary_click(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect;
    rt.secondary_down(x + w / 2., y + h / 2.);
    rt.secondary_up(x + w / 2., y + h / 2.);
    rt.frame(0.);
    rt.settle_all();
}

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

#[test]
fn playlist_track_menu_opens_its_album_and_primary_artist() {
    let mut rt = runtime("playlist:list0", "restored");
    let song = rt.state.app.page_songs().unwrap()[0].clone();
    let album = Page::Album(super::super::encode(song.album_id.as_deref().unwrap()));
    let artist = Page::Artist(super::super::encode(song.credits.ids().next().unwrap()));
    let key = rt.state.table.key(0).to_owned();
    secondary_click(&mut rt, &key);
    assert!(has_key(&rt, "go-to-album") && has_key(&rt, "go-to-artist"));
    assert!(rt.accessibility_action("go-to-album", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &album);
    assert!(rt.state.favorite_menu.is_none());

    let mut rt = runtime("playlist:list0", "restored");
    let key = rt.state.table.key(0).to_owned();
    secondary_click(&mut rt, &key);
    assert!(rt.accessibility_action("go-to-artist", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &artist);
    assert!(rt.state.favorite_menu.is_none());
}

#[test]
fn album_page_track_menu_omits_go_to_album_but_opens_the_artist() {
    let mut rt = runtime("album:alb0", "restored");
    let album = rt.state.app.album.as_ref().unwrap().clone();
    let song = rt.state.app.page_songs().unwrap()[0].clone();
    assert_eq!(song.album_id.as_deref(), Some(album.id.as_str()));
    let artist = Page::Artist(super::super::encode(song.credits.ids().next().unwrap()));
    let key = rt.state.table.key(0).to_owned();
    secondary_click(&mut rt, &key);
    assert!(!has_key(&rt, "go-to-album"));
    assert!(has_key(&rt, "go-to-artist"));
    assert!(rt.accessibility_action("go-to-artist", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &artist);

    let mut rt = runtime("album:alb0", "restored");
    let key = rt.state.table.key(1).to_owned();
    secondary_click(&mut rt, &key);
    assert!(has_key(&rt, "go-to-album"));
}

#[test]
fn album_tile_menu_opens_the_primary_artist() {
    let mut rt = runtime("albums", "restored");
    let album = rt
        .state
        .app
        .albums
        .iter()
        .find(|album| album.id == "alb0")
        .unwrap()
        .clone();
    let artist = Page::Artist(super::super::encode(album.credits.ids().next().unwrap()));
    secondary_click(&mut rt, "album-alb0");
    assert!(rt.state.favorite_menu.is_some());
    assert!(!has_key(&rt, "go-to-album"));
    assert!(rt.accessibility_action("go-to-artist", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &artist);
}

#[test]
fn player_bar_track_menu_opens_the_album_and_primary_artist() {
    let mut rt = runtime("albums", "restored");
    let song = rt.state.app.transport.song().unwrap().clone();
    let album = Page::Album(super::super::encode(song.album_id.as_deref().unwrap()));
    let [x, y, w, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Now playing"))
        .unwrap()
        .rect;
    rt.secondary_down(x + w / 2., y + h / 2.);
    rt.secondary_up(x + w / 2., y + h / 2.);
    rt.frame(0.);
    rt.settle_all();
    assert!(has_key(&rt, "go-to-album") && has_key(&rt, "go-to-artist"));
    assert!(rt.accessibility_action("go-to-album", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &album);
}

#[test]
fn queue_menu_opens_the_track_album_and_primary_artist() {
    let mut rt = runtime("albums", "queue-menu");
    let id = rt.state.queue_menu.unwrap();
    let song = rt
        .state
        .app
        .transport
        .queue
        .upcoming()
        .iter()
        .find(|entry| entry.id == id)
        .and_then(|entry| rt.state.app.transport.queue.song(entry))
        .cloned()
        .unwrap();
    let album = Page::Album(super::super::encode(song.album_id.as_deref().unwrap()));
    let artist = Page::Artist(super::super::encode(song.credits.ids().next().unwrap()));
    assert!(rt.accessibility_action("queue-go-to-album", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &album);
    assert!(rt.state.queue_menu.is_none());

    rt.update(|s, _| s.queue_menu = Some(id));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.accessibility_action("queue-go-to-artist", rune::accesskit::Action::Click, None));
    rt.frame(0.);
    assert_eq!(rt.state.app.presentation.page(), &artist);
    assert!(rt.state.queue_menu.is_none());
}

#[test]
fn tracklist_styles_choose_cover_rows_and_leave_album_pages_plain() {
    use crate::settings::TracklistStyle;

    let row_rect = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing row {key}"))
            .rect
    };
    let cover_rect = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    };

    let mut playlist = runtime("playlist:list0", "");
    let key = playlist.state.table.key(0).to_owned();
    assert_eq!(row_rect(&playlist, &key)[3], crate::theme::ROW_HEIGHT);
    assert!(cover_rect(&playlist, &format!("track-cover-{key}")).is_none());
    playlist.update(|s, _| {
        s.app.presentation.settings.tracklist_style = TracklistStyle::Artwork;
    });
    playlist.frame(0.);
    playlist.settle_all();
    let cover = cover_rect(&playlist, &format!("track-cover-{key}"))
        .expect("an artwork row draws its cover");
    assert_eq!(cover[2], crate::theme::TRACK_COVER_SIZE);
    assert_eq!(row_rect(&playlist, &key)[3], crate::theme::ROW_HEIGHT);
    let scale = playlist.env().scale;
    let [x, y, w, h] = cover.map(|value| value * scale);
    assert!(
        playlist.instances.iter().any(|image| {
            image.params[1] == rune::render::KIND_IMAGE
                && image.rect[0] >= x - 1.
                && image.rect[1] >= y - 1.
                && image.rect[0] + image.rect[2] <= x + w + 1.
                && image.rect[1] + image.rect[3] <= y + h + 1.
        }),
        "the loaded cover is painted inside the row"
    );

    let mut album = runtime("album:alb0", "");
    album.update(|s, _| {
        s.app.presentation.settings.tracklist_style = TracklistStyle::Artwork;
    });
    album.frame(0.);
    album.settle_all();
    let album_key = album.state.table.key(0).to_owned();
    assert_eq!(row_rect(&album, &album_key)[3], crate::theme::ROW_HEIGHT);
    assert!(
        cover_rect(&album, &format!("track-cover-{album_key}")).is_none(),
        "album pages keep comfortable rows because every cover would repeat"
    );
    album.update(|s, _| {
        s.app.presentation.settings.tracklist_style = TracklistStyle::Compact;
    });
    album.frame(0.);
    album.settle_all();
    assert_eq!(
        row_rect(&album, &album_key)[3],
        crate::theme::THIN_ROW_HEIGHT,
        "an explicit compact choice still shortens album rows"
    );

    playlist.update(|s, _| {
        s.app.presentation.settings.tracklist_style = TracklistStyle::Compact;
    });
    playlist.frame(0.);
    playlist.settle_all();
    assert_eq!(row_rect(&playlist, &key)[3], crate::theme::THIN_ROW_HEIGHT);
}

#[test]
fn tracklist_style_chips_switch_the_setting() {
    use crate::settings::TracklistStyle;
    let click = rune::accesskit::Action::Click;
    let mut rt = runtime("settings", "appearance");
    assert_eq!(
        rt.state.app.presentation.settings.tracklist_style,
        TracklistStyle::Comfortable
    );
    for (key, style) in [
        ("tracklist-compact", TracklistStyle::Compact),
        ("tracklist-artwork", TracklistStyle::Artwork),
        ("tracklist-comfortable", TracklistStyle::Comfortable),
    ] {
        assert!(rt.accessibility_action(key, click, None), "missing {key}");
        rt.frame(0.);
        assert_eq!(rt.state.app.presentation.settings.tracklist_style, style);
    }
}

#[test]
fn player_bar_star_stays_beside_a_long_credit_at_narrow_widths() {
    for theme in ["", "light"] {
        for width in [700., 760., 1280.] {
            let mut rt = runtime("playlist:list0", theme);
            rt.set_viewport((width, 800.), 2.);
            rt.update(|s, _| {
                if let Some(Collection::Playlist { songs, .. }) =
                    s.app.presentation.navidrome_search.collection.get_mut()
                {
                    *songs = vec![Song {
                        id: "long".into(),
                        title: "A Considerably Longer Song Title Than Usual".into(),
                        artist: "Annenmaykantereit, Giant Rooks, and Friends".into(),
                        duration: 60.,
                        ..Default::default()
                    }];
                }
                s.sync_tracks();
            });
            rt.frame(0.);
            rt.settle_all();
            assert!(rt.accessibility_action("playlist-play", rune::accesskit::Action::Click, None));
            rt.frame(0.);
            settle(&mut rt);
            assert_eq!(rt.state.app.transport.song().unwrap().id, "long");
            let elements = rt.elements();
            let rect = |key| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .rect
            };
            let [meta_x, _, meta_width, _] = rect("playing-track");
            let [star_x, _, star_width, _] = rect("player-star");
            let [shuffle_x, ..] = rect("player-shuffle");
            assert!(
                star_x + star_width <= meta_x + meta_width + 0.5,
                "star leaves the now playing area at {width} {theme:?}"
            );
            assert!(
                star_x + star_width <= shuffle_x,
                "star overlaps shuffle at {width} {theme:?}"
            );
        }
    }
}
