//! Runs a [`Player`] and its [`Engine`] on one thread.
//!
//! Intents from the shell, its answers to platform requests and events from
//! libvlc (sent from libvlc's threads) arrive on one channel. The thread
//! applies them in order, runs the returned commands, passes platform
//! requests on, and publishes the model after each batch when it changed,
//! saving the session to the store when [`Autosave`] says so. Nothing is
//! shared between threads but the channel.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use platform::{Output, Request};

use crate::resume::{Autosave, Save, Store};
use crate::{Clock, Engine, EngineError, EngineEvent, Intent, Msg, Player, PlayerModel};

enum Envelope {
    Msg(Msg),
    Shutdown,
}

/// Where an engine sends its events. Cheap to clone; sending never blocks
/// and never fails (events sent after shutdown are dropped).
#[derive(Clone)]
pub struct EventSink(Sender<Envelope>);

impl EventSink {
    pub fn send(&self, event: EngineEvent) {
        let _ = self.0.send(Envelope::Msg(Msg::Engine(event)));
    }
}

/// Controls a running player. Dropping it stops the thread, which drops the
/// engine (and so releases libvlc) before `drop` returns.
pub struct PlayerHandle {
    tx: Sender<Envelope>,
    thread: Option<JoinHandle<()>>,
}

impl PlayerHandle {
    pub fn send(&self, intent: Intent) {
        let _ = self.tx.send(Envelope::Msg(Msg::Intent(intent)));
    }

    /// Answer a platform request.
    pub fn resolve(&self, id: u64, output: Output) {
        let _ = self.tx.send(Envelope::Msg(Msg::Platform { id, output }));
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Envelope::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Start a player thread. `make_engine` runs on that thread, so the engine
/// need not be `Send`. `on_model` runs on it too, after each change, and
/// `on_request` for each platform request; answers come back through
/// [`PlayerHandle::resolve`]. With a `store`, the session is saved to it.
pub fn spawn<E, F, C, O, R>(
    make_engine: F,
    clock: C,
    store: Option<Box<dyn Store>>,
    mut on_model: O,
    mut on_request: R,
) -> Result<PlayerHandle, EngineError>
where
    E: Engine,
    F: FnOnce(EventSink) -> Result<E, EngineError> + Send + 'static,
    C: Clock + Send + 'static,
    O: FnMut(&PlayerModel) + Send + 'static,
    R: FnMut(Request) + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let sink = EventSink(tx.clone());
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);

    let thread = thread::Builder::new()
        .name("player".into())
        .spawn(move || {
            let mut engine = match make_engine(sink) {
                Ok(engine) => {
                    let _ = ready_tx.send(Ok(()));
                    engine
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let mut out = Outputs {
                on_model: &mut on_model,
                on_request: &mut on_request,
                store,
                autosave: Autosave::new(),
            };
            run(&rx, &mut engine, &clock, &mut out);
        })
        .map_err(|e| EngineError(format!("cannot start the player thread: {e}")))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(PlayerHandle {
            tx,
            thread: Some(thread),
        }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            let _ = thread.join();
            Err(EngineError(
                "the player thread exited during startup".into(),
            ))
        }
    }
}

struct Outputs<'a, O, R> {
    on_model: &'a mut O,
    on_request: &'a mut R,
    store: Option<Box<dyn Store>>,
    autosave: Autosave,
}

fn run<E: Engine, O: FnMut(&PlayerModel), R: FnMut(Request)>(
    rx: &Receiver<Envelope>,
    engine: &mut E,
    clock: &impl Clock,
    out: &mut Outputs<'_, O, R>,
) {
    let mut player = Player::new();
    let mut published = player.model().clone();
    (out.on_model)(&published);

    while let Ok(first) = rx.recv() {
        let mut next = Some(first);
        while let Some(envelope) = next {
            match envelope {
                Envelope::Shutdown => return,
                Envelope::Msg(msg) => {
                    for command in player.update(msg, clock.now_us()) {
                        engine.execute(command);
                    }
                    for request in player.take_requests() {
                        (out.on_request)(request);
                    }
                }
            }
            next = rx.try_recv().ok();
        }
        if *player.model() != published {
            published = player.model().clone();
            (out.on_model)(&published);
            if let Some(store) = &mut out.store {
                // A failed save only loses that save: playback goes on.
                let _ = match out.autosave.check(&published, clock.now_us()) {
                    Some(Save::Write(snapshot)) => store.save(&snapshot),
                    Some(Save::Clear) => store.clear(),
                    None => Ok(()),
                };
            }
        }
    }
}
