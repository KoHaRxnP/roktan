//! OBS Studio obs-websocket v5 protocol primitives.
//!
//! This crate currently provides protocol validation, authentication, request
//! construction, and event normalization. A live WebSocket transport is a
//! separate implementation step; these primitives do not imply a connection
//! to a running OBS instance.

mod adapter;
mod protocol;

pub use adapter::{ObsAdapter, ObsAdapterConfig};

pub use protocol::{
    build_identify, build_request, normalize_event, parse_hello, parse_identified, parse_message,
    parse_request_response, parse_scene_list, ObsError, ObsHello, ObsMessage, ObsRequestResponse,
    ObsScene, OBS_RPC_VERSION,
};
