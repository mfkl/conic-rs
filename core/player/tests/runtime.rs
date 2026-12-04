//! The player thread with a fake engine: intents and engine events go
//! through one channel and come out as published models, in order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use player::runtime::{self, EventSink};
use player::{
    Command, Engine, EngineError, EngineEvent, EngineState, FakeClock, Intent, MediaItem,
    PlayerModel, Status, StopReason,
};

/// Answers each Load like libvlc would for a short clip that plays through.
struct FakeEngine {
    sink: EventSink,
    log: Arc<Mutex<Vec<Command>>>,
    dropped: Arc<AtomicBool>,
}

impl Engine for FakeEngine {
    fn execute(&mut self, command: Command) {
        if let Command::Load { generation, .. } = &command {
            self.sink.send(EngineEvent::State(EngineState::Opening));
            self.sink.send(EngineEvent::Capabilities {
                seekable: true,
                pausable: true,
            });
            self.sink.send(EngineEvent::State(EngineState::Playing));
            self.sink.send(EngineEvent::MediaStopping {
                generation: Some(*generation),
                reason: StopReason::EndOfStream,
            });
        }
        self.log.lock().unwrap().push(command);
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

fn wait_for(
    rx: &Receiver<PlayerModel>,
    what: &str,
    pred: impl Fn(&PlayerModel) -> bool,
) -> PlayerModel {
    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(m) if pred(&m) => return m,
            Ok(_) => continue,
            Err(e) => panic!("no model where {what}: {e}"),
        }
    }
}

#[test]
fn intents_and_engine_events_flow_through_one_thread() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let dropped = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (engine_log, engine_dropped) = (log.clone(), dropped.clone());
    let handle = runtime::spawn(
        move |sink| {
            Ok(FakeEngine {
                sink,
                log: engine_log,
                dropped: engine_dropped,
            })
        },
        FakeClock::at(0),
        None,
        move |m: &PlayerModel| tx.send(m.clone()).unwrap(),
        |_| {},
    )
    .unwrap();

    let first = wait_for(&rx, "the initial model is published", |_| true);
    assert_eq!(first.status, Status::Idle);

    let queue: Vec<_> = ["a.mkv", "b.mkv"]
        .iter()
        .map(MediaItem::from_path)
        .collect();
    handle.send(Intent::Open {
        items: queue.clone(),
        start: 0,
    });
    let ended = wait_for(&rx, "the queue played through", |m| {
        m.status == Status::Ended
    });
    assert_eq!(ended.index, Some(1));

    let loads: Vec<_> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|c| matches!(c, Command::Load { .. }))
        .cloned()
        .collect();
    assert_eq!(
        loads,
        vec![
            Command::Load {
                item: queue[0].clone(),
                generation: 1
            },
            Command::Load {
                item: queue[1].clone(),
                generation: 2
            },
        ]
    );

    drop(handle);
    assert!(
        dropped.load(Ordering::SeqCst),
        "dropping the handle drops the engine"
    );
}

#[test]
fn an_engine_that_fails_to_start_is_reported() {
    let result = runtime::spawn(
        |_sink| Err::<FakeEngine, _>(EngineError("no libvlc".into())),
        FakeClock::at(0),
        None,
        |_: &PlayerModel| {},
        |_| {},
    );
    assert_eq!(result.err(), Some(EngineError("no libvlc".into())));
}
