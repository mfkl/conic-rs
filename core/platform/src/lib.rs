//! Platform services as data.
//!
//! The core never calls a shell. When it needs a platform service it returns
//! a [`Request`]; the shell performs it with its native API and answers with
//! the request's id and an [`Output`], which reaches the core like any other
//! message. So the core never blocks on a shell, and tests drive it by
//! reading requests and feeding outputs back.

/// A platform service the core asks a shell for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub effect: Effect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Open again a document the shell handed over in an earlier run, by the
    /// durable URI it gave with it (an Android `content://` URI), and answer
    /// with an MRL libvlc can open now, such as `fd://12`.
    OpenDocument { uri: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// The document is open: libvlc reads it from `mrl`.
    Opened { mrl: String },
    /// The service could not be performed; the core goes on without it.
    Failed,
}
