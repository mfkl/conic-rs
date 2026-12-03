//! Runs a [`Player`] and its [`Engine`] on one thread.
//!
//! Intents from the shell and events from libvlc (sent from libvlc's threads)
//! arrive on one channel. The thread applies them in order, runs the returned
//! commands, and publishes the model after each batch when it changed. Nothing
//! is shared between threads but the channel.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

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
/// need not be `Send`. `on_model` runs on it too, after each change.
pub fn spawn<E, F, C, O>(
    make_engine: F,
    clock: C,
    mut on_model: O,
) -> Result<PlayerHandle, EngineError>
where
    E: Engine,
    F: FnOnce(EventSink) -> Result<E, EngineError> + Send + 'static,
    C: Clock + Send + 'static,
    O: FnMut(&PlayerModel) + Send + 'static,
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
            run(&rx, &mut engine, &clock, &mut on_model);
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

fn run<E: Engine>(
    rx: &Receiver<Envelope>,
    engine: &mut E,
    clock: &impl Clock,
    on_model: &mut impl FnMut(&PlayerModel),
) {
    let mut player = Player::new();
    let mut published = player.model().clone();
    on_model(&published);

    while let Ok(first) = rx.recv() {
        let mut next = Some(first);
        while let Some(envelope) = next {
            match envelope {
                Envelope::Shutdown => return,
                Envelope::Msg(msg) => {
                    for command in player.update(msg, clock.now_us()) {
                        engine.execute(command);
                    }
                }
            }
            next = rx.try_recv().ok();
        }
        if *player.model() != published {
            published = player.model().clone();
            on_model(&published);
        }
    }
}
