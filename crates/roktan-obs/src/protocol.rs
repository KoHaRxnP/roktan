use base64::{engine::general_purpose::STANDARD, Engine as _};
use roktan_core::Id;
use roktan_events::EventEnvelope;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const OBS_RPC_VERSION: u32 = 1;
const OBS_EVENT_SOURCE: &str = "obs";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObsMessage {
    pub op: u8,
    pub d: Value,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObsHello {
    pub obs_studio_version: String,
    pub obs_websocket_version: String,
    pub rpc_version: u32,
    pub authentication: Option<ObsAuthenticationChallenge>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObsAuthenticationChallenge {
    pub challenge: String,
    pub salt: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObsScene {
    pub name: String,
    pub uuid: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObsRequestResponse {
    pub request_type: String,
    pub request_id: String,
    pub success: bool,
    pub code: u32,
    pub comment: Option<String>,
    pub response_data: Value,
}

#[derive(Debug, Error, PartialEq)]
pub enum ObsError {
    #[error("invalid OBS WebSocket message: {0}")]
    InvalidMessage(String),
    #[error("unsupported OBS RPC version: {0}")]
    UnsupportedRpcVersion(u32),
    #[error("OBS authentication is required but no password was supplied")]
    PasswordRequired,
    #[error("OBS authentication challenge is malformed")]
    InvalidAuthenticationChallenge,
    #[error("OBS authentication password was supplied but authentication is not requested")]
    UnexpectedPassword,
    #[error("OBS request failed ({code}): {comment}")]
    RequestFailed { code: u32, comment: String },
    #[error("OBS response does not contain a valid scene list")]
    InvalidSceneList,
    #[error("OBS event timestamp must not be negative")]
    InvalidTimestamp,
    #[error("OBS event payload is malformed")]
    InvalidEvent,
    #[error("event validation failed: {0}")]
    EventValidation(String),
}

pub fn parse_message(raw: &str) -> Result<ObsMessage, ObsError> {
    let value: Value =
        serde_json::from_str(raw).map_err(|error| ObsError::InvalidMessage(error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| ObsError::InvalidMessage("message must be an object".into()))?;
    let op = object
        .get("op")
        .and_then(Value::as_u64)
        .and_then(|value| u8::try_from(value).ok())
        .ok_or_else(|| ObsError::InvalidMessage("op must be an unsigned byte".into()))?;
    let data = object
        .get("d")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| ObsError::InvalidMessage("d must be an object".into()))?;
    Ok(ObsMessage { op, d: data })
}

pub fn parse_hello(message: &ObsMessage) -> Result<ObsHello, ObsError> {
    if message.op != 0 {
        return Err(ObsError::InvalidMessage("expected Hello opcode 0".into()));
    }
    let data = &message.d;
    let rpc_version = required_u32(data, "rpcVersion")?;
    if rpc_version < OBS_RPC_VERSION {
        return Err(ObsError::UnsupportedRpcVersion(rpc_version));
    }

    let authentication = match data.get("authentication") {
        None => None,
        Some(value) => {
            let challenge = value
                .get("challenge")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or(ObsError::InvalidAuthenticationChallenge)?;
            let salt = value
                .get("salt")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or(ObsError::InvalidAuthenticationChallenge)?;
            Some(ObsAuthenticationChallenge {
                challenge: challenge.into(),
                salt: salt.into(),
            })
        }
    };

    Ok(ObsHello {
        obs_studio_version: required_string(data, "obsStudioVersion")?,
        obs_websocket_version: required_string(data, "obsWebSocketVersion")?,
        rpc_version,
        authentication,
    })
}

pub fn build_identify(
    hello: &ObsHello,
    password: Option<&str>,
    event_subscriptions: u32,
) -> Result<ObsMessage, ObsError> {
    if hello.rpc_version < OBS_RPC_VERSION {
        return Err(ObsError::UnsupportedRpcVersion(hello.rpc_version));
    }

    let mut data = Map::new();
    data.insert("rpcVersion".into(), json!(OBS_RPC_VERSION));
    data.insert("eventSubscriptions".into(), json!(event_subscriptions));

    match (&hello.authentication, password) {
        (Some(challenge), Some(password)) => {
            data.insert(
                "authentication".into(),
                json!(authentication_response(password, challenge)?),
            );
        }
        (Some(_), None) => return Err(ObsError::PasswordRequired),
        (None, Some(_)) => return Err(ObsError::UnexpectedPassword),
        (None, None) => {}
    }

    Ok(ObsMessage {
        op: 1,
        d: Value::Object(data),
    })
}

fn authentication_response(
    password: &str,
    challenge: &ObsAuthenticationChallenge,
) -> Result<String, ObsError> {
    let mut secret_hash = Sha256::new();
    secret_hash.update(password.as_bytes());
    secret_hash.update(challenge.salt.as_bytes());
    let secret = STANDARD.encode(secret_hash.finalize());

    let mut response_hash = Sha256::new();
    response_hash.update(secret.as_bytes());
    response_hash.update(challenge.challenge.as_bytes());
    Ok(STANDARD.encode(response_hash.finalize()))
}

pub fn parse_identified(message: &ObsMessage) -> Result<u32, ObsError> {
    if message.op != 2 {
        return Err(ObsError::InvalidMessage(
            "expected Identified opcode 2".into(),
        ));
    }
    required_u32(&message.d, "negotiatedRpcVersion")
}

pub fn build_request(
    request_type: &str,
    request_id: &str,
    request_data: Value,
) -> Result<ObsMessage, ObsError> {
    if request_type.trim().is_empty() || request_id.trim().is_empty() || !request_data.is_object() {
        return Err(ObsError::InvalidMessage(
            "request type, request id, and object request data are required".into(),
        ));
    }
    Ok(ObsMessage {
        op: 6,
        d: json!({
            "requestType": request_type,
            "requestId": request_id,
            "requestData": request_data,
        }),
    })
}

pub fn parse_request_response(message: &ObsMessage) -> Result<ObsRequestResponse, ObsError> {
    if message.op != 7 {
        return Err(ObsError::InvalidMessage(
            "expected RequestResponse opcode 7".into(),
        ));
    }
    let data = &message.d;
    let status = data
        .get("requestStatus")
        .and_then(Value::as_object)
        .ok_or_else(|| ObsError::InvalidMessage("requestStatus must be an object".into()))?;
    let success = status
        .get("result")
        .and_then(Value::as_bool)
        .ok_or_else(|| ObsError::InvalidMessage("requestStatus.result must be boolean".into()))?;
    let code = status
        .get("code")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| ObsError::InvalidMessage("requestStatus.code must be a u32".into()))?;
    let comment = status
        .get("comment")
        .and_then(Value::as_str)
        .map(str::to_owned);

    Ok(ObsRequestResponse {
        request_type: required_string(data, "requestType")?,
        request_id: required_string(data, "requestId")?,
        success,
        code,
        comment,
        response_data: data
            .get("responseData")
            .cloned()
            .unwrap_or_else(|| json!({})),
    })
}

pub fn parse_scene_list(response: &ObsRequestResponse) -> Result<Vec<ObsScene>, ObsError> {
    if response.request_type != "GetSceneList" {
        return Err(ObsError::InvalidSceneList);
    }
    if !response.success {
        return Err(ObsError::RequestFailed {
            code: response.code,
            comment: response.comment.clone().unwrap_or_default(),
        });
    }
    let scenes = response
        .response_data
        .get("scenes")
        .and_then(Value::as_array)
        .ok_or(ObsError::InvalidSceneList)?;

    scenes
        .iter()
        .map(|scene| {
            let name = scene
                .get("sceneName")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or(ObsError::InvalidSceneList)?;
            let uuid = scene
                .get("sceneUuid")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Ok(ObsScene {
                name: name.into(),
                uuid,
            })
        })
        .collect()
}

pub fn normalize_event(
    message: &ObsMessage,
    workspace_id: Id,
    occurred_at_unix_ms: i64,
) -> Result<Option<EventEnvelope>, ObsError> {
    if message.op != 5 {
        return Err(ObsError::InvalidMessage("expected Event opcode 5".into()));
    }
    if occurred_at_unix_ms < 0 {
        return Err(ObsError::InvalidTimestamp);
    }
    let event_type = message
        .d
        .get("eventType")
        .and_then(Value::as_str)
        .ok_or(ObsError::InvalidEvent)?;
    let event_data = message
        .d
        .get("eventData")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let normalized_type = match event_type {
        "StreamStateChanged" => "obs.stream.state_changed",
        "CurrentProgramSceneChanged" => "obs.scene.program_changed",
        "CurrentPreviewSceneChanged" => "obs.scene.preview_changed",
        "SceneCreated" => "obs.scene.created",
        "SceneRemoved" => "obs.scene.removed",
        "SceneNameChanged" => "obs.scene.renamed",
        _ => return Ok(None),
    };

    EventEnvelope::new(
        Id::new(),
        workspace_id,
        normalized_type,
        1,
        occurred_at_unix_ms,
        OBS_EVENT_SOURCE,
        event_data,
    )
    .map(Some)
    .map_err(|error| ObsError::EventValidation(error.to_string()))
}

fn required_string(data: &Value, key: &str) -> Result<String, ObsError> {
    data.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| ObsError::InvalidMessage(format!("{key} must be a non-empty string")))
}

fn required_u32(data: &Value, key: &str) -> Result<u32, ObsError> {
    data.get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| ObsError::InvalidMessage(format!("{key} must be a u32")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hello_with_auth() -> ObsHello {
        ObsHello {
            obs_studio_version: "30.2.2".into(),
            obs_websocket_version: "5.5.2".into(),
            rpc_version: 1,
            authentication: Some(ObsAuthenticationChallenge {
                challenge: "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=".into(),
                salt: "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=".into(),
            }),
        }
    }

    #[test]
    fn parses_hello_and_builds_authenticated_identify() {
        let message = parse_message(
            r#"{"op":0,"d":{"obsStudioVersion":"30.2.2","obsWebSocketVersion":"5.5.2","rpcVersion":1,"authentication":{"challenge":"+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=","salt":"lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI="}}}"#,
        )
        .unwrap();
        let hello = parse_hello(&message).unwrap();
        let identify = build_identify(&hello, Some("supersecretpassword"), 33).unwrap();
        assert_eq!(identify.op, 1);
        assert_eq!(
            identify.d["authentication"],
            "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
        );
    }

    #[test]
    fn identify_requires_password_only_when_challenged() {
        assert_eq!(
            build_identify(&hello_with_auth(), None, 0).unwrap_err(),
            ObsError::PasswordRequired
        );
        let no_auth = ObsHello {
            authentication: None,
            ..hello_with_auth()
        };
        assert!(build_identify(&no_auth, None, 0).is_ok());
        assert_eq!(
            build_identify(&no_auth, Some("unused"), 0).unwrap_err(),
            ObsError::UnexpectedPassword
        );
    }

    #[test]
    fn parses_identified_and_builds_requests() {
        let identified = ObsMessage {
            op: 2,
            d: json!({"negotiatedRpcVersion": 1}),
        };
        assert_eq!(parse_identified(&identified).unwrap(), 1);
        let request = build_request("GetSceneList", "request-1", json!({})).unwrap();
        assert_eq!(request.op, 6);
        assert_eq!(request.d["requestType"], "GetSceneList");
    }

    #[test]
    fn parses_scene_list_and_request_failures() {
        let response = ObsRequestResponse {
            request_type: "GetSceneList".into(),
            request_id: "request-1".into(),
            success: true,
            code: 100,
            comment: None,
            response_data: json!({
                "scenes": [
                    {"sceneName": "Starting", "sceneUuid": "scene-1"},
                    {"sceneName": "Live"}
                ]
            }),
        };
        let scenes = parse_scene_list(&response).unwrap();
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].name, "Starting");
        assert_eq!(scenes[1].uuid, None);

        let failed = ObsRequestResponse {
            success: false,
            code: 600,
            comment: Some("Not found".into()),
            ..response
        };
        assert!(matches!(
            parse_scene_list(&failed),
            Err(ObsError::RequestFailed { code: 600, .. })
        ));
    }

    #[test]
    fn normalizes_supported_events_and_ignores_unknown_events() {
        let workspace_id = Id::new();
        let event = ObsMessage {
            op: 5,
            d: json!({
                "eventType": "CurrentProgramSceneChanged",
                "eventData": {"sceneName": "Live"}
            }),
        };
        let normalized = normalize_event(&event, workspace_id, 1234)
            .unwrap()
            .unwrap();
        assert_eq!(normalized.event_type(), "obs.scene.program_changed");
        assert_eq!(normalized.source(), "obs");
        assert_eq!(normalized.payload()["sceneName"], "Live");

        let unknown = ObsMessage {
            op: 5,
            d: json!({"eventType": "FutureEvent", "eventData": {}}),
        };
        assert!(normalize_event(&unknown, workspace_id, 1234)
            .unwrap()
            .is_none());
    }

    #[test]
    fn rejects_malformed_protocol_messages() {
        assert!(parse_message(r#"{"op":256,"d":{}}"#).is_err());
        assert!(parse_message(r#"{"op":0,"d":[]}"#).is_err());
        assert!(parse_identified(&ObsMessage {
            op: 1,
            d: json!({"negotiatedRpcVersion": 1})
        })
        .is_err());
    }
}
