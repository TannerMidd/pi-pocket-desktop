pub mod client;
pub mod compat;
pub mod discovery;
pub mod login_env;
pub mod poll;
pub mod proc_util;
pub mod sse;
pub mod types;

pub use client::{DesignSessionStream, PippenSpeechStream, PocketClient, ProtocolError, SignInLink};
pub use discovery::{
    DEFAULT_LOCAL_URL, LocalDiscovery, default_data_dir, discover_local_server, is_pid_alive,
    read_owner_token, read_running_server, spawn_local_desktop_server,
    spawn_server_from_source_with_access,
};
pub use sse::{
    SseErrorKind, SseFrame, SseParser, classify_reqwest_error, parse_sse_event, run_sse_loop,
};
pub use types::*;
