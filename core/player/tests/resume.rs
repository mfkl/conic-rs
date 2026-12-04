//! Saving the session and bringing it back in a later run: the restore in the
//! state machine, the autosave rules, the file store, and the runtime saving
//! as it plays.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use platform::{Effect, Output, Request};
use player::resume::{
    Autosave, FileStore, SAVE_PERIOD_US, Save, SavedItem, Snapshot, Source, Store,
};
use player::runtime::{self, EventSink};
use player::{
    Command, Engine, EngineEvent, EngineState, FakeClock, Intent, MediaItem, Msg, Player,
    PlayerModel, Status, StopReason, Timepoint,
};

const S: i64 = 1_000_000;

fn path(name: &str) -> SavedItem {
    SavedItem {
        source: Source::Path(PathBuf::from(format!("/media/{name}.mkv"))),
        title: name.to_owned(),
    }
}

fn document(uri: &str, title: &str) -> SavedItem {
    SavedItem {
        source: Source::Document(uri.to_owned()),
        title: title.to_owned(),
    }
}

fn snapshot(items: Vec<SavedItem>, index: usize, time_us: i64) -> Snapshot {
    Snapshot {
        items,
        index,
        time_us,
    }
}

fn intent(p: &mut Player, intent: Intent) -> Vec<Command> {
    p.update(Msg::Intent(intent), 0)
}

fn event(p: &mut Player, event: EngineEvent) -> Vec<Command> {
    p.update(Msg::Engine(event), 0)
}

fn answer(p: &mut Player, id: u64, output: Output) -> Vec<Command> {
    p.update(Msg::Platform { id, output }, 0)
}

/// The media plays, as libvlc reports it.
fn plays(p: &mut Player) -> Vec<Command> {
    let mut commands = event(
        p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    commands.extend(event(p, EngineEvent::State(EngineState::Playing)));
    commands
}

fn loaded(commands: &[Command]) -> Vec<MediaItem> {
    commands
        .iter()
        .filter_map(|c| match c {
            Command::Load { item, .. } => Some(item.clone()),
            _ => None,
        })
        .collect()
}

mod restore {
    use super::*;

    #[test]
    fn a_desktop_session_loads_at_once_then_seeks_and_pauses() {
        let mut p = Player::new();
        let commands = intent(
            &mut p,
            Intent::Restore(snapshot(vec![path("a"), path("b")], 1, 42 * S)),
        );
        assert_eq!(loaded(&commands).len(), 1);
        assert_eq!(loaded(&commands)[0].title, "b");
        let m = p.model();
        assert_eq!(m.queue.len(), 2);
        assert_eq!(m.index, Some(1));
        assert_eq!(m.status, Status::Opening);
        assert_eq!(m.timepoint, Some(Timepoint::paused(42 * S, 0)));

        assert_eq!(
            plays(&mut p),
            vec![
                Command::SeekTo {
                    time_us: 42 * S,
                    fast: false
                },
                Command::Pause
            ]
        );
    }

    #[test]
    fn a_mobile_session_waits_for_the_surface_paused() {
        let mut p = Player::new();
        intent(&mut p, Intent::VideoSurface { attached: false });
        let commands = intent(&mut p, Intent::Restore(snapshot(vec![path("a")], 0, 7 * S)));
        assert!(commands.is_empty());
        assert_eq!(p.model().status, Status::Paused);
        assert_eq!(p.model().timepoint, Some(Timepoint::paused(7 * S, 0)));

        let commands = intent(&mut p, Intent::VideoSurface { attached: true });
        assert_eq!(loaded(&commands)[0].title, "a");
        assert_eq!(
            plays(&mut p),
            vec![
                Command::SeekTo {
                    time_us: 7 * S,
                    fast: false
                },
                Command::Pause
            ]
        );
    }

    #[test]
    fn documents_are_opened_by_the_shell_first() {
        let mut p = Player::new();
        let commands = intent(
            &mut p,
            Intent::Restore(snapshot(
                vec![path("a"), document("content://doc/b", "b")],
                1,
                3 * S,
            )),
        );
        assert!(
            commands.is_empty(),
            "nothing loads before the document is open"
        );
        assert_eq!(p.model().status, Status::Idle);
        let requests = p.take_requests();
        assert_eq!(
            requests,
            vec![Request {
                id: requests[0].id,
                effect: Effect::OpenDocument {
                    uri: "content://doc/b".into()
                },
            }]
        );
        assert!(
            p.take_requests().is_empty(),
            "each request is handed over once"
        );

        let commands = answer(
            &mut p,
            requests[0].id,
            Output::Opened {
                mrl: "fd://9".into(),
            },
        );
        let item = &loaded(&commands)[0];
        assert_eq!(item.mrl.as_deref(), Some("fd://9"));
        assert_eq!(item.title, "b");
        assert_eq!(
            item.uri.as_deref(),
            Some("content://doc/b"),
            "saved again next time"
        );
        assert_eq!(p.model().index, Some(1));
    }

    #[test]
    fn a_document_that_fails_is_left_out() {
        let mut p = Player::new();
        intent(
            &mut p,
            Intent::Restore(snapshot(
                vec![document("content://doc/a", "a"), path("b")],
                1,
                0,
            )),
        );
        let id = p.take_requests()[0].id;
        let commands = answer(&mut p, id, Output::Failed);
        assert_eq!(loaded(&commands)[0].title, "b");
        assert_eq!(p.model().queue.len(), 1);
        assert_eq!(p.model().index, Some(0));
    }

    #[test]
    fn nothing_is_restored_when_the_current_document_fails() {
        let mut p = Player::new();
        intent(
            &mut p,
            Intent::Restore(snapshot(
                vec![path("a"), document("content://doc/b", "b")],
                1,
                0,
            )),
        );
        let id = p.take_requests()[0].id;
        assert!(answer(&mut p, id, Output::Failed).is_empty());
        assert_eq!(p.model().status, Status::Idle);
        assert!(p.model().queue.is_empty());
    }

    #[test]
    fn opening_media_drops_a_restore_still_waiting() {
        let mut p = Player::new();
        intent(
            &mut p,
            Intent::Restore(snapshot(vec![document("content://doc/a", "a")], 0, 0)),
        );
        let id = p.take_requests()[0].id;
        intent(
            &mut p,
            Intent::Open {
                items: vec![MediaItem::from_path("/media/new.mkv")],
                start: 0,
            },
        );
        let late = answer(
            &mut p,
            id,
            Output::Opened {
                mrl: "fd://3".into(),
            },
        );
        assert!(late.is_empty());
        assert_eq!(p.model().queue[0].title, "new");
    }

    #[test]
    fn a_restore_after_something_was_opened_is_ignored() {
        let mut p = Player::new();
        intent(
            &mut p,
            Intent::Open {
                items: vec![MediaItem::from_path("/media/new.mkv")],
                start: 0,
            },
        );
        let commands = intent(&mut p, Intent::Restore(snapshot(vec![path("a")], 0, 0)));
        assert!(commands.is_empty());
        assert_eq!(p.model().queue[0].title, "new");
    }

    #[test]
    fn a_snapshot_pointing_past_its_queue_is_ignored() {
        let mut p = Player::new();
        assert!(intent(&mut p, Intent::Restore(snapshot(vec![path("a")], 1, 0))).is_empty());
        assert_eq!(p.model().status, Status::Idle);
    }
}

mod autosave {
    use super::*;

    fn model(status: Status, queue: Vec<MediaItem>, index: usize, tp: Timepoint) -> PlayerModel {
        let mut p = Player::new();
        intent(
            &mut p,
            Intent::Open {
                items: queue,
                start: index,
            },
        );
        let mut m = p.model().clone();
        m.status = status;
        m.timepoint = Some(tp);
        m
    }

    fn files(names: &[&str]) -> Vec<MediaItem> {
        names
            .iter()
            .map(|n| MediaItem::from_path(format!("/media/{n}.mkv")))
            .collect()
    }

    fn written(save: Option<Save>) -> Snapshot {
        match save {
            Some(Save::Write(s)) => s,
            other => panic!("expected a write, got {other:?}"),
        }
    }

    /// Playing from `time` at date 0.
    fn playing_from(time_us: i64) -> Timepoint {
        Timepoint {
            time_us,
            length_us: 600 * S,
            rate: 1.0,
            system_date_us: Some(0),
        }
    }

    #[test]
    fn nothing_is_saved_or_cleared_before_media_opens() {
        let mut a = Autosave::new();
        let mut p = Player::new();
        assert_eq!(a.check(p.model(), 0), None);
        intent(&mut p, Intent::VideoSurface { attached: false });
        assert_eq!(a.check(p.model(), 0), None);
    }

    #[test]
    fn a_new_queue_is_saved_at_once() {
        let mut a = Autosave::new();
        let m = model(
            Status::Opening,
            files(&["a", "b"]),
            1,
            Timepoint::paused(0, 0),
        );
        let s = written(a.check(&m, 0));
        assert_eq!(s.items, vec![path("a"), path("b")]);
        assert_eq!(s.index, 1);
        assert_eq!(s.time_us, 0);
    }

    #[test]
    fn while_playing_the_position_is_saved_every_period() {
        let mut a = Autosave::new();
        let m = model(Status::Playing, files(&["a"]), 0, playing_from(10 * S));
        written(a.check(&m, 0));
        assert_eq!(a.check(&m, S), None);
        assert_eq!(a.check(&m, SAVE_PERIOD_US - 1), None);
        let s = written(a.check(&m, SAVE_PERIOD_US));
        assert_eq!(s.time_us, 10 * S + SAVE_PERIOD_US);
    }

    #[test]
    fn a_pause_and_a_seek_while_paused_are_saved_at_once() {
        let mut a = Autosave::new();
        let mut m = model(Status::Playing, files(&["a"]), 0, playing_from(0));
        written(a.check(&m, 0));
        m.status = Status::Paused;
        m.timepoint = Some(Timepoint::paused(2 * S, 600 * S));
        assert_eq!(written(a.check(&m, 2 * S)).time_us, 2 * S);
        assert_eq!(a.check(&m, 3 * S), None, "nothing moved");
        m.timepoint = Some(Timepoint::paused(90 * S, 600 * S));
        assert_eq!(written(a.check(&m, 3 * S)).time_us, 90 * S);
    }

    #[test]
    fn moving_in_the_queue_is_saved_at_once() {
        let mut a = Autosave::new();
        let mut m = model(Status::Playing, files(&["a", "b"]), 0, playing_from(0));
        written(a.check(&m, 0));
        m.index = Some(1);
        assert_eq!(written(a.check(&m, S)).index, 1);
    }

    #[test]
    fn the_end_of_the_queue_clears_once() {
        let mut a = Autosave::new();
        let mut m = model(Status::Playing, files(&["a"]), 0, playing_from(0));
        written(a.check(&m, 0));
        m.status = Status::Ended;
        assert_eq!(a.check(&m, S), Some(Save::Clear));
        assert_eq!(a.check(&m, 2 * S), None);
    }

    #[test]
    fn an_error_keeps_what_was_saved() {
        let mut a = Autosave::new();
        let mut m = model(Status::Playing, files(&["a"]), 0, playing_from(0));
        written(a.check(&m, 0));
        m.status = Status::Error;
        assert_eq!(a.check(&m, 60 * S), None);
    }

    #[test]
    fn a_descriptor_is_saved_by_its_uri_and_left_out_without_one() {
        let queue = vec![
            MediaItem::from_mrl("fd://4", "picked").with_uri("content://doc/picked"),
            MediaItem::from_mrl("fd://5", "no uri"),
            MediaItem::from_mrl("https://example.org/a.mp4", "stream"),
        ];
        let mut a = Autosave::new();
        let m = model(Status::Playing, queue, 2, playing_from(0));
        let s = written(a.check(&m, 0));
        assert_eq!(
            s.items,
            vec![
                document("content://doc/picked", "picked"),
                SavedItem {
                    source: Source::Mrl("https://example.org/a.mp4".into()),
                    title: "stream".into()
                },
            ]
        );
        assert_eq!(s.index, 1);
    }

    #[test]
    fn a_current_item_that_cannot_reopen_clears() {
        let mut a = Autosave::new();
        let m = model(
            Status::Playing,
            vec![MediaItem::from_mrl("fd://5", "no uri")],
            0,
            playing_from(0),
        );
        assert_eq!(a.check(&m, 0), Some(Save::Clear));
    }
}

mod file_store {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("conic-resume-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("state").join("session.json")
    }

    #[test]
    fn a_saved_session_loads_back() {
        let path = temp_path("roundtrip");
        let mut store = FileStore::new(&path);
        assert_eq!(store.load(), None);
        let s = snapshot(
            vec![
                path_item("a"),
                document("content://doc/b", "b"),
                SavedItem {
                    source: Source::Mrl("https://example.org/c.mp4".into()),
                    title: "c".into(),
                },
            ],
            1,
            12 * S,
        );
        store.save(&s).unwrap();
        assert_eq!(FileStore::new(&path).load(), Some(s));
        store.clear().unwrap();
        assert_eq!(store.load(), None);
        store.clear().unwrap();
    }

    fn path_item(name: &str) -> SavedItem {
        path(name)
    }

    #[test]
    fn an_unreadable_or_newer_file_is_no_session() {
        let path = temp_path("bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(FileStore::new(&path).load(), None);
        std::fs::write(&path, br#"{"version":2,"items":[],"index":0,"time_us":0}"#).unwrap();
        assert_eq!(FileStore::new(&path).load(), None);
    }
}

mod runtime_saves {
    use super::*;

    /// Plays whatever it loads; the test ends it.
    struct Engine1(EventSink);

    impl Engine for Engine1 {
        fn execute(&mut self, command: Command) {
            if let Command::Load { .. } = command {
                self.0.send(EngineEvent::Capabilities {
                    seekable: true,
                    pausable: true,
                });
                self.0.send(EngineEvent::State(EngineState::Playing));
            }
        }
    }

    fn end(sink: &EventSink, generation: u64) {
        sink.send(EngineEvent::MediaStopping {
            generation: Some(generation),
            reason: StopReason::EndOfStream,
        });
    }

    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<Save>>>);

    impl Store for Recorder {
        fn save(&mut self, snapshot: &Snapshot) -> io::Result<()> {
            self.0.lock().unwrap().push(Save::Write(snapshot.clone()));
            Ok(())
        }
        fn clear(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().push(Save::Clear);
            Ok(())
        }
    }

    fn wait_for(rx: &Receiver<PlayerModel>, pred: impl Fn(&PlayerModel) -> bool) {
        loop {
            let m = rx.recv_timeout(Duration::from_secs(5)).expect("a model");
            if pred(&m) {
                return;
            }
        }
    }

    #[test]
    fn the_queue_is_saved_as_it_plays_and_cleared_at_its_end() {
        let saves = Recorder::default();
        let (tx, rx) = mpsc::channel();
        let (sink_tx, sink_rx) = mpsc::channel();
        let handle = runtime::spawn(
            move |sink: EventSink| {
                sink_tx.send(sink.clone()).unwrap();
                Ok(Engine1(sink))
            },
            FakeClock::at(0),
            Some(Box::new(saves.clone())),
            move |m: &PlayerModel| tx.send(m.clone()).unwrap(),
            |_| {},
        )
        .unwrap();
        handle.send(Intent::Open {
            items: vec![
                MediaItem::from_path("/media/a.mkv"),
                MediaItem::from_path("/media/b.mkv"),
            ],
            start: 0,
        });
        let sink = sink_rx.recv().unwrap();
        wait_for(&rx, |m| m.status == Status::Playing && m.index == Some(0));
        end(&sink, 1);
        wait_for(&rx, |m| m.status == Status::Playing && m.index == Some(1));
        end(&sink, 2);
        wait_for(&rx, |m| m.status == Status::Ended);
        drop(handle);

        let saves = saves.0.lock().unwrap();
        let indexes: Vec<_> = saves
            .iter()
            .map(|s| match s {
                Save::Write(s) => Some(s.index),
                Save::Clear => None,
            })
            .collect();
        assert_eq!(indexes.first(), Some(&Some(0)));
        assert!(indexes.contains(&Some(1)));
        assert_eq!(indexes.last(), Some(&None), "cleared at the end");
    }

    #[test]
    fn requests_reach_the_shell_and_answers_come_back() {
        let (req_tx, req_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let handle = runtime::spawn(
            |sink| Ok(Engine1(sink)),
            FakeClock::at(0),
            None,
            move |m: &PlayerModel| tx.send(m.clone()).unwrap(),
            move |r: Request| req_tx.send(r).unwrap(),
        )
        .unwrap();
        handle.send(Intent::Restore(snapshot(
            vec![document("content://doc/a", "a")],
            0,
            0,
        )));
        let request = req_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        handle.resolve(
            request.id,
            Output::Opened {
                mrl: "fd://3".into(),
            },
        );
        wait_for(&rx, |m| {
            m.current().and_then(|i| i.mrl.as_deref()) == Some("fd://3")
        });
    }
}
