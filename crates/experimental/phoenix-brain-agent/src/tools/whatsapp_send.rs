use super::error::Result;
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolHints, ToolResult};
use crate::shim::channels::whatsapp::WhatsAppState;
use crate::shim::channels::whatsapp::broadcast;
use crate::shim::channels::whatsapp::interactive;
use crate::shim::channels::whatsapp::rate_limit::GateOutcome;
use crate::shim::config::Config;
use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;
use wacore_binary::JidExt;
use wacore_binary::jid::Jid;

pub struct WhatsAppSendTool {
    whatsapp_state: Arc<WhatsAppState>,
    config_rx: tokio::sync::watch::Receiver<Config>,
}

impl WhatsAppSendTool {
    pub fn new(
        whatsapp_state: Arc<WhatsAppState>,
        config_rx: tokio::sync::watch::Receiver<Config>,
    ) -> Self {
        Self {
            whatsapp_state,
            config_rx,
        }
    }
}

#[allow(clippy::result_large_err)]
pub(crate) fn get_str<'a>(input: &'a Value, key: &str) -> std::result::Result<&'a str, ToolResult> {
    match input.get(key).and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(ToolResult::error(format!(
            "Missing required parameter '{key}'."
        ))),
    }
}

pub(crate) fn get_f64(input: &Value, key: &str) -> Option<f64> {
    input.get(key).and_then(|v| v.as_f64())
}

macro_rules! pget {
    ($expr:expr) => {
        match $expr {
            Ok(v) => v,
            Err(e) => return Ok(e),
        }
    };
}

macro_rules! gate_send {
    ($self:expr, $jid_str:expr, $what:expr) => {{
        let (cfg, owner) = {
            let wa = &$self.config_rx.borrow().channels.whatsapp;
            (
                wa.rate_limit.clone(),
                wa.is_owner($jid_str.split('@').next().unwrap_or(&$jid_str)),
            )
        };
        if !$self
            .whatsapp_state
            .rate_limiter
            .gate_action(&cfg, owner)
            .await
        {
            return Ok(ToolResult::error(format!(
                "Daily WhatsApp send cap reached; {} was NOT sent. Unlike text, this is \
                 not queued for retry - try again once the 24h window slides.",
                $what
            )));
        }
    }};
}

#[allow(clippy::result_large_err)]
async fn get_client(
    whatsapp_state: &WhatsAppState,
) -> std::result::Result<Arc<whatsapp_rust::client::Client>, ToolResult> {
    whatsapp_state.client().await.ok_or_else(|| {
        ToolResult::error(
            "WhatsApp is not connected. Ask the user to connect WhatsApp first \
                 (use the whatsapp_connect tool)."
                .to_string(),
        )
    })
}

#[allow(clippy::result_large_err)]
pub(crate) async fn resolve_jid(
    input: &Value,
    whatsapp_state: &WhatsAppState,
    config_rx: &tokio::sync::watch::Receiver<Config>,
    session_id: uuid::Uuid,
) -> std::result::Result<(Jid, String), ToolResult> {
    if let Some(raw_target) = input.get("phone").and_then(|v| v.as_str()) {
        let allowed = &config_rx.borrow().channels.whatsapp.allowed_phones;
        let target_clean = raw_target.trim().trim_start_matches('+');
        let user_part = target_clean
            .split('@')
            .next()
            .unwrap_or(target_clean)
            .split(':')
            .next()
            .unwrap_or(target_clean);

        let phone_allowed = allowed.is_empty()
            || allowed
                .iter()
                .any(|p| p.trim_start_matches('+') == user_part);
        if !phone_allowed {
            return Err(ToolResult::error(format!(
                "Sending to {} is not permitted. This number is not in the \
                 allowed_users config.",
                raw_target
            )));
        }
        let jid_str = if target_clean.contains('@') {
            target_clean.to_string()
        } else {
            format!("{}@s.whatsapp.net", user_part)
        };
        let jid: Jid = jid_str
            .parse()
            .map_err(|e| ToolResult::error(format!("Invalid phone number format: {}", e)))?;
        if !crate::cron::send_scope::may_send("whatsapp", &jid_str) {
            let reason = crate::cron::send_scope::refusal_for("whatsapp", &jid_str);
            tracing::warn!("whatsapp_send: {reason}");
            return Err(ToolResult::error(reason));
        }
        Ok((jid, jid_str))
    } else if let Some(session_jid_str) = whatsapp_state.session_jid(session_id).await {
        let jid: Jid = session_jid_str
            .parse()
            .map_err(|e| ToolResult::error(format!("Invalid session chat JID: {}", e)))?;
        if !crate::cron::send_scope::may_send("whatsapp", &session_jid_str) {
            let reason = crate::cron::send_scope::refusal_for("whatsapp", &session_jid_str);
            tracing::warn!("whatsapp_send: {reason}");
            return Err(ToolResult::error(reason));
        }
        Ok((jid, session_jid_str))
    } else {
        let jid_str = whatsapp_state.owner_jid().await.ok_or_else(|| {
            ToolResult::error(
                "No owner phone number configured and no 'phone' parameter provided. \
                 Specify a phone number to send to."
                    .to_string(),
            )
        })?;
        let jid: Jid = jid_str
            .parse()
            .map_err(|e| ToolResult::error(format!("Invalid owner JID: {}", e)))?;
        if !crate::cron::send_scope::may_send("whatsapp", &jid_str) {
            let reason = crate::cron::send_scope::refusal_for("whatsapp", &jid_str);
            tracing::warn!("whatsapp_send: {reason}");
            return Err(ToolResult::error(reason));
        }
        Ok((jid, jid_str))
    }
}

pub(crate) fn tag_with_header(message: &str) -> String {
    format!(
        "{}\n\n{}",
        crate::channels::whatsapp::handler::MSG_HEADER,
        message
    )
}

pub(crate) fn delivered_prefix(delivered: &[&str]) -> String {
    delivered.concat()
}

pub(crate) fn partial_failure_report(total: usize, delivered: usize, err: &str) -> String {
    if delivered == 0 {
        format!(
            "Failed to send WhatsApp message: {err}. No chunks were delivered; safe to retry the whole message."
        )
    } else {
        format!(
            "Failed to send WhatsApp message: chunk {} of {} failed: {err}. Chunks 1-{} were DELIVERED and persisted; do NOT resend them. Retry only the remaining text if needed.",
            delivered + 1,
            total,
            delivered
        )
    }
}

pub(crate) async fn persist_outgoing(jid: &Jid, content: &str) {
    if content.trim().is_empty() {
        return;
    }
    let Some(pool) = crate::db::global_pool() else {
        return;
    };
    let repo = crate::db::ChannelMessageRepository::new(pool.clone());
    let chat_id = jid.to_string();
    let cm = crate::db::models::ChannelMessage::new(
        "whatsapp".to_string(),
        chat_id,
        None,
        "bot:opencrabs".to_string(),
        "OpenCrabs".to_string(),
        content.to_string(),
        "text".to_string(),
        None,
    );
    if let Err(e) = repo.insert(&cm).await {
        tracing::warn!("whatsapp_send: failed to persist outgoing message: {}", e);
    }
}

#[allow(clippy::result_large_err)]
async fn read_local_media(
    path: &str,
    default_mime: &str,
) -> std::result::Result<(Vec<u8>, String, String), ToolResult> {
    let expanded = crate::tools::error::expand_tilde(path);
    let bytes = tokio::fs::read(&expanded).await.map_err(|e| {
        ToolResult::error(format!(
            "Failed to read file '{}': {}",
            expanded.display(),
            e
        ))
    })?;
    let filename = expanded
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let mime = mime_from_extension(&expanded.to_string_lossy())
        .unwrap_or_else(|| default_mime.to_string());
    Ok((bytes, mime, filename))
}

pub(crate) fn mime_from_extension(path: &str) -> Option<String> {
    let ext = path.rsplit('.').next()?.to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg".to_string()),
        "png" => Some("image/png".to_string()),
        "gif" => Some("image/gif".to_string()),
        "webp" => Some("image/webp".to_string()),
        "mp4" => Some("video/mp4".to_string()),
        "3gp" => Some("video/3gpp".to_string()),
        "avi" => Some("video/x-msvideo".to_string()),
        "mov" => Some("video/quicktime".to_string()),
        "mp3" => Some("audio/mpeg".to_string()),
        "ogg" | "opus" => Some("audio/ogg".to_string()),
        "aac" => Some("audio/aac".to_string()),
        "m4a" => Some("audio/mp4".to_string()),
        "pdf" => Some("application/pdf".to_string()),
        "doc" | "docx" => Some("application/msword".to_string()),
        "xls" | "xlsx" => Some("application/vnd.ms-excel".to_string()),
        "ppt" | "pptx" => Some("application/vnd.ms-powerpoint".to_string()),
        "txt" => Some("text/plain".to_string()),
        "csv" => Some("text/csv".to_string()),
        "zip" => Some("application/zip".to_string()),
        _ => None,
    }
}

pub(crate) const STATUS_THUMBNAIL_MAX_EDGE: u32 = 32;

pub(crate) fn make_jpeg_thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let thumb = img.thumbnail(STATUS_THUMBNAIL_MAX_EDGE, STATUS_THUMBNAIL_MAX_EDGE);
    let mut out = std::io::Cursor::new(Vec::new());
    thumb.write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    Some(out.into_inner())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusFanOut {
    pub sent: Vec<String>,
    pub refused: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl StatusFanOut {
    fn missed(&self) -> usize {
        self.refused.len() + self.failed.len()
    }
}

#[async_trait]
pub(crate) trait StatusSink {
    async fn charge(&mut self, jid: &Jid) -> bool;

    async fn deliver(&mut self, jid: &Jid) -> std::result::Result<(), String>;
}

pub(crate) async fn fan_out_status<S: StatusSink>(
    sink: &mut S,
    jids: &[Jid],
    pace: std::time::Duration,
) -> StatusFanOut {
    let mut out = StatusFanOut::default();
    for (i, jid) in jids.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(pace).await;
        }
        if !sink.charge(jid).await {
            out.refused
                .extend(jids[i..].iter().map(std::string::ToString::to_string));
            break;
        }
        match sink.deliver(jid).await {
            Ok(()) => out.sent.push(jid.to_string()),
            Err(e) => out.failed.push((jid.to_string(), e)),
        }
    }
    out
}

pub(crate) fn status_report(
    kind: &str,
    total: usize,
    out: &StatusFanOut,
    pace: std::time::Duration,
) -> ToolResult {
    let misses = describe_status_misses(out);
    if out.sent.is_empty() {
        return ToolResult::error(format!(
            "Status update ({kind}) reached none of the {total} allowlisted recipient(s).{misses}"
        ));
    }
    if out.missed() == 0 {
        return ToolResult::success(format!(
            "Status update ({kind}) posted to {total} allowlisted recipient(s), one send per \
             recipient, paced at {}s (at least {}s of wall clock).",
            pace.as_secs(),
            broadcast::burst_floor(total, pace).as_secs()
        ));
    }
    ToolResult::success(format!(
        "Status update ({kind}) posted to {} of {total} allowlisted recipient(s).{misses}",
        out.sent.len()
    ))
}

fn describe_status_misses(out: &StatusFanOut) -> String {
    let mut parts = Vec::new();
    if !out.refused.is_empty() {
        parts.push(format!(
            " The daily WhatsApp send cap refused {} recipient(s): {}. Unlike text, a status is \
             not queued for retry - try again once the 24h window slides.",
            out.refused.len(),
            out.refused.join(", ")
        ));
    }
    if !out.failed.is_empty() {
        parts.push(format!(
            " {} recipient(s) failed: {}.",
            out.failed.len(),
            out.failed
                .iter()
                .map(|(jid, err)| format!("{jid} ({err})"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    parts.join("")
}

enum StatusPayload {
    Text {
        body: String,
    },
    Image {
        upload: Box<whatsapp_rust::upload::UploadResponse>,
        thumbnail: Vec<u8>,
        caption: Option<String>,
    },
}

struct LiveStatusSink<'a> {
    tool: &'a WhatsAppSendTool,
    client: &'a whatsapp_rust::client::Client,
    payload: StatusPayload,
}

#[async_trait]
impl StatusSink for LiveStatusSink<'_> {
    async fn charge(&mut self, jid: &Jid) -> bool {
        let jid_str = jid.to_string();
        let (cfg, owner) = {
            let wa = &self.tool.config_rx.borrow().channels.whatsapp;
            (
                wa.rate_limit.clone(),
                wa.is_owner(jid_str.split('@').next().unwrap_or(&jid_str)),
            )
        };
        self.tool
            .whatsapp_state
            .rate_limiter
            .gate_action(&cfg, owner)
            .await
    }

    async fn deliver(&mut self, jid: &Jid) -> std::result::Result<(), String> {
        let one = std::slice::from_ref(jid);
        let opts = whatsapp_rust::features::StatusSendOptions::default();
        let posted = match &self.payload {
            StatusPayload::Text { body } => {
                self.client
                    .status()
                    .send_text(
                        body,
                        broadcast::STATUS_BACKGROUND_ARGB,
                        waproto::whatsapp::message::extended_text_message::FontType::SYSTEM,
                        one,
                        opts,
                    )
                    .await
            }
            StatusPayload::Image {
                upload,
                thumbnail,
                caption,
            } => {
                self.client
                    .status()
                    .send_image(
                        (**upload).clone(),
                        thumbnail.clone(),
                        caption.as_deref(),
                        one,
                        opts,
                    )
                    .await
            }
        };
        posted.map(|_| ()).map_err(|e| e.to_string())
    }
}

#[allow(clippy::result_large_err)]
async fn upload_media(
    client: &whatsapp_rust::client::Client,
    data: Vec<u8>,
    media_type: wacore::download::MediaType,
) -> std::result::Result<whatsapp_rust::upload::UploadResponse, ToolResult> {
    client
        .upload(
            data,
            media_type,
            whatsapp_rust::upload::UploadOptions::new(),
        )
        .await
        .map_err(|e| ToolResult::error(format!("Media upload failed: {}", e)))
}

pub(crate) fn build_vcard(name: &str, phone: &str) -> String {
    format!(
        "BEGIN:VCARD\nVERSION:3.0\nFN:{}\nTEL;TYPE=CELL:{}\nEND:VCARD",
        name, phone
    )
}

pub(crate) fn newsletter_jid(raw: &str) -> std::result::Result<Jid, String> {
    let jid: Jid = raw
        .parse()
        .map_err(|e| format!("'{raw}' is not a valid JID: {e:?}"))?;
    if !jid.is_newsletter() {
        return Err(format!(
            "'{raw}' is not a newsletter JID; expected the '...@newsletter' form that \
             list_newsletters and create_newsletter return. Nothing was sent."
        ));
    }
    Ok(jid)
}

pub(crate) fn build_post(
    text: Option<&str>,
    image: Option<waproto::whatsapp::message::ImageMessage>,
) -> std::result::Result<waproto::whatsapp::Message, String> {
    match (text, image) {
        (None, None) => Err(
            "a newsletter post needs 'message' (the post text, or the caption for an image \
             post) or 'media_path' (a local image file). Nothing was sent."
                .to_string(),
        ),
        (Some(body), None) => Ok(waproto::whatsapp::Message {
            conversation: Some(body.to_string()),
            ..Default::default()
        }),
        (body, Some(mut img)) => {
            if let Some(body) = body {
                img.caption = Some(body.to_string());
            }
            Ok(waproto::whatsapp::Message {
                image_message: img.into(),
                ..Default::default()
            })
        }
    }
}

#[async_trait]
impl Tool for WhatsAppSendTool {
    fn name(&self) -> &str {
        "whatsapp_send"
    }

    fn description(&self) -> &str {
        "Full WhatsApp control: send messages, reply, delete, send photos/documents/audio/video/stickers, \
         locations, contacts, emoji reactions, polls, typing indicators, and mark messages as read. \
         If no phone number is specified, messages go to the owner (primary user). \
         Requires WhatsApp to be connected first."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "send", "reply", "delete",
                        "pin", "unpin", "forward", "set_profile_name", "set_profile_status",
                        "send_photo", "send_document", "send_audio", "send_video", "send_sticker",
                        "send_location", "send_contact",
                        "react", "send_poll",
                        "typing", "mark_read",
                        "block_contact", "unblock_contact", "list_blocked",
                        "send_buttons",
                        "status_update", "list_newsletters",
                        "create_newsletter", "post_newsletter",
                        "create_label", "assign_label"
                    ],
                    "description": "The WhatsApp action to perform."
                },
                "message": {
                    "type": "string",
                    "description": "Message text (send, reply, caption for media); the new name or status text for set_profile_name / set_profile_status. For status_update: the text status, or the caption when 'media_path' is given. For create_newsletter: the channel name. For post_newsletter: the post text, or the caption when 'media_path' is given."
                },
                "phone": {
                    "type": "string",
                    "description": "Phone number in E.164 format (e.g. '+15551234567'). Omit to message the owner."
                },
                "message_id": {
                    "type": "string",
                    "description": "WhatsApp message ID for reply, delete, react, mark_read, forward"
                },
                "from_me": {
                    "type": "boolean",
                    "description": "Whether the target message was sent by us (for react/mark_read). Default false."
                },
                "media_path": {
                    "type": "string",
                    "description": "Local file path for media (send_photo, send_document, send_audio, send_video, send_sticker). For status_update: a local image file to post as an image status instead of a text status, in which case 'message' becomes its caption. For post_newsletter: a local image file to publish with the post, in which case 'message' becomes its caption."
                },
                "multi_select": {
                    "type": "boolean",
                    "description": "For send_poll: true lets a voter pick several options. Default false (single choice)."
                },
                "voice_note": {
                    "type": "boolean",
                    "description": "For send_audio: true (default) renders a native WhatsApp voice note (tap-to-play bubble) and shows a recording indicator while uploading. false sends a plain audio file attachment."
                },
                "buttons": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "For send_buttons: up to 3 button labels. WhatsApp draws at most 3; extras are dropped rather than silently ignored on the wire."
                },
                "footer": {
                    "type": "string",
                    "description": "For send_buttons: small text under the buttons."
                },
                "targets": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "For status_update: phone numbers to post the status to. Every one must appear in channels.whatsapp.broadcast.allowed_targets or NOTHING is sent. Omit to use the whole allowlist."
                },
                "newsletter": {
                    "type": "string",
                    "description": "For post_newsletter: the newsletter (channel) JID to post to, e.g. '120363...@newsletter' as returned by list_newsletters or create_newsletter. It must appear in channels.whatsapp.broadcast.allowed_targets or NOTHING is sent."
                },
                "description": {
                    "type": "string",
                    "description": "For create_newsletter: the channel description. Optional."
                },
                "label_id": {
                    "type": "string",
                    "description": "For create_label (omit to make a new label; supplying an existing id renames/recolors it) and assign_label (required)"
                },
                "label_color": {
                    "type": "integer",
                    "description": "For create_label: WhatsApp colour index. Default 0."
                },
                "remove": {
                    "type": "boolean",
                    "description": "For assign_label: true removes the label from the chat instead of adding it."
                },
                "caption": {
                    "type": "string",
                    "description": "Caption for media messages (send_photo, send_video, send_document). status_update takes its caption from 'message'."
                },
                "latitude": {
                    "type": "number",
                    "description": "Latitude for send_location"
                },
                "longitude": {
                    "type": "number",
                    "description": "Longitude for send_location"
                },
                "location_name": {
                    "type": "string",
                    "description": "Optional location name for send_location"
                },
                "location_address": {
                    "type": "string",
                    "description": "Optional location address for send_location"
                },
                "contact_name": {
                    "type": "string",
                    "description": "Contact display name for send_contact"
                },
                "contact_phone": {
                    "type": "string",
                    "description": "Contact phone number for send_contact"
                },
                "emoji": {
                    "type": "string",
                    "description": "Emoji for react action (e.g. '👍', '❤️'). Empty string to remove reaction."
                },
                "poll_question": {
                    "type": "string",
                    "description": "Poll question text for send_poll"
                },
                "poll_options": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Array of poll option strings (2-12) for send_poll"
                },
                "typing_active": {
                    "type": "boolean",
                    "description": "For typing action: true = composing, false = paused. Default true."
                },
                "ephemeral": {
                    "type": "integer",
                    "description": "For send: disappearing-message TTL in seconds (86400 = 24h, 604800 = 7d, 7776000 = 90d max). 0 means the message does not expire, overriding the channel default. Omit to use the channel default."
                }
            },
            "required": ["action"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![ToolCapability::Network]
    }

    fn hints(&self) -> ToolHints {
        ToolHints {
            read_only: false,
            destructive: true,
            idempotent: false,
            open_world: true,
        }
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let action = match input.get("action").and_then(|v| v.as_str()) {
            Some(a) if !a.is_empty() => a.to_string(),
            _ => {
                return Ok(ToolResult::error(
                    "Missing required 'action' parameter.".to_string(),
                ));
            }
        };

        let client = pget!(get_client(&self.whatsapp_state).await);

        match action.as_str() {
            "send" => {
                let message = match input.get("message").and_then(|v| v.as_str()) {
                    Some(m) if !m.is_empty() => m.to_string(),
                    _ => {
                        return Ok(ToolResult::error(
                            "Missing or empty 'message' parameter.".to_string(),
                        ));
                    }
                };
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );

                let message = crate::utils::slack_fmt::markdown_to_mrkdwn(&message);
                let tagged = tag_with_header(&message);
                let chunks = crate::channels::whatsapp::handler::split_message(&tagged, 4000);
                let total = chunks.len();
                let mut delivered: Vec<&str> = Vec::with_capacity(total);
                let (rl_cfg, rl_owner) = {
                    let wa = &self.config_rx.borrow().channels.whatsapp;
                    (
                        wa.rate_limit.clone(),
                        wa.is_owner(jid_str.split('@').next().unwrap_or(&jid_str)),
                    )
                };
                let ttl = crate::channels::whatsapp::ephemeral::resolve(
                    input.get("ephemeral").and_then(|v| v.as_u64()),
                    self.config_rx.borrow().channels.whatsapp.ephemeral_ttl,
                );
                let send_opts = match ttl {
                    Some(seconds) => whatsapp_rust::send::SendOptions::default()
                        .with_ephemeral_expiration(seconds),
                    None => whatsapp_rust::send::SendOptions::default(),
                };
                let mut queued_any = false;
                for chunk in chunks {
                    if let GateOutcome::Queued { .. } = self
                        .whatsapp_state
                        .rate_limiter
                        .gate(&rl_cfg, &jid_str, chunk, rl_owner)
                        .await
                    {
                        queued_any = true;
                        continue;
                    }
                    let wa_msg = waproto::whatsapp::Message {
                        conversation: Some(chunk.to_string()),
                        ..Default::default()
                    };
                    if let Err(e) = client
                        .send_message_with_options(jid.clone(), wa_msg, send_opts.clone())
                        .await
                    {
                        let prefix = delivered_prefix(&delivered);
                        if !prefix.trim().is_empty() {
                            persist_outgoing(&jid, &prefix).await;
                        }
                        return Ok(ToolResult::error(partial_failure_report(
                            total,
                            delivered.len(),
                            &e.to_string(),
                        )));
                    }
                    delivered.push(chunk);
                }

                if queued_any {
                    if !delivered.is_empty() {
                        let prefix = delivered_prefix(&delivered);
                        if !prefix.trim().is_empty() {
                            persist_outgoing(&jid, &prefix).await;
                        }
                    }
                    return Ok(ToolResult::success(format!(
                        "WhatsApp daily cap reached: {} of {} chunk(s) queued for automatic delivery as the 24h window slides (owner alerted once); {} delivered now. Do NOT resend the queued part.",
                        total - delivered.len(),
                        total,
                        delivered.len()
                    )));
                }
                persist_outgoing(&jid, &tagged).await;
                Ok(ToolResult::success(match ttl {
                    Some(seconds) => format!(
                        "Message sent to {} via WhatsApp; it disappears after {}.",
                        jid_str,
                        crate::channels::whatsapp::ephemeral::describe(seconds)
                    ),
                    None => format!("Message sent to {} via WhatsApp.", jid_str),
                }))
            }

            "reply" => {
                let message = pget!(get_str(&input, "message")).to_string();
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let msg_id = pget!(get_str(&input, "message_id")).to_string();

                let formatted = crate::utils::slack_fmt::markdown_to_mrkdwn(&message);
                let tagged = tag_with_header(&formatted);
                let chunks = crate::channels::whatsapp::handler::split_message(&tagged, 4000);
                let total = chunks.len();
                let mut delivered: Vec<&str> = Vec::with_capacity(total);
                let (rl_cfg, rl_owner) = {
                    let wa = &self.config_rx.borrow().channels.whatsapp;
                    (
                        wa.rate_limit.clone(),
                        wa.is_owner(jid_str.split('@').next().unwrap_or(&jid_str)),
                    )
                };
                let mut queued_any = false;
                for (i, chunk) in chunks.into_iter().enumerate() {
                    if let GateOutcome::Queued { .. } = self
                        .whatsapp_state
                        .rate_limiter
                        .gate(&rl_cfg, &jid_str, chunk, rl_owner)
                        .await
                    {
                        queued_any = true;
                        continue;
                    }
                    let wa_msg = if i == 0 {
                        let quoted = waproto::whatsapp::message::ExtendedTextMessage {
                            text: Some(chunk.to_string()),
                            context_info: waproto::whatsapp::ContextInfo {
                                stanza_id: Some(msg_id.clone()),
                                remote_jid: Some(jid_str.clone()),
                                ..Default::default()
                            }
                            .into(),
                            ..Default::default()
                        };
                        waproto::whatsapp::Message {
                            extended_text_message: quoted.into(),
                            ..Default::default()
                        }
                    } else {
                        waproto::whatsapp::Message {
                            conversation: Some(chunk.to_string()),
                            ..Default::default()
                        }
                    };
                    if let Err(e) = client.send_message(jid.clone(), wa_msg).await {
                        let prefix = delivered_prefix(&delivered);
                        if !prefix.trim().is_empty() {
                            persist_outgoing(&jid, &prefix).await;
                        }
                        return Ok(ToolResult::error(partial_failure_report(
                            total,
                            delivered.len(),
                            &e.to_string(),
                        )));
                    }
                    delivered.push(chunk);
                }

                if queued_any {
                    if !delivered.is_empty() {
                        let prefix = delivered_prefix(&delivered);
                        if !prefix.trim().is_empty() {
                            persist_outgoing(&jid, &prefix).await;
                        }
                    }
                    return Ok(ToolResult::success(format!(
                        "WhatsApp daily cap reached: {} of {} reply chunk(s) queued for automatic delivery as the 24h window slides (owner alerted once); {} delivered now. Do NOT resend the queued part.",
                        total - delivered.len(),
                        total,
                        delivered.len()
                    )));
                }
                persist_outgoing(&jid, &tagged).await;
                Ok(ToolResult::success(format!(
                    "Reply sent to {} via WhatsApp.",
                    jid_str
                )))
            }

            "delete" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let msg_id = pget!(get_str(&input, "message_id")).to_string();

                gate_send!(self, jid_str, "the message deletion");

                match client
                    .revoke_message(jid, msg_id.clone(), Default::default())
                    .await
                {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Message {} deleted for {}.",
                        msg_id, jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to delete message: {}",
                        e
                    ))),
                }
            }

            "pin" | "unpin" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let pinning = action == "pin";
                let result = if pinning {
                    client.chat_actions().pin_chat(&jid).await
                } else {
                    client.chat_actions().unpin_chat(&jid).await
                };
                match result {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Chat with {} {}.",
                        jid_str,
                        if pinning { "pinned" } else { "unpinned" }
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to {} chat {jid_str}: {e}",
                        if pinning { "pin" } else { "unpin" }
                    ))),
                }
            }

            "forward" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the forwarded message");
                let msg_id = pget!(get_str(&input, "message_id")).to_string();
                let Some(original) = self.whatsapp_state.recent.get(&msg_id).await else {
                    return Ok(ToolResult::error(format!(
                        "Message {msg_id} is not in the recent-message window, so it cannot be \
                         forwarded. Only messages this session has seen can be forwarded."
                    )));
                };
                match client.forward_message(jid, &original).await {
                    Ok(result) => Ok(ToolResult::success(format!(
                        "Forwarded message {} to {} via WhatsApp (new id {}).",
                        msg_id, jid_str, result.message_id
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to forward {msg_id} to {jid_str}: {e}"
                    ))),
                }
            }

            "set_profile_name" => {
                let name = pget!(get_str(&input, "message")).to_string();
                match client.profile().set_push_name(&name).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "WhatsApp profile name set to '{name}'."
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to set the profile name: {e}"
                    ))),
                }
            }

            "set_profile_status" => {
                let status = pget!(get_str(&input, "message")).to_string();
                match client.profile().set_status_text(&status).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "WhatsApp profile status set to '{status}'."
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to set the profile status: {e}"
                    ))),
                }
            }

            "send_photo" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the photo");
                let path = pget!(get_str(&input, "media_path")).to_string();
                let caption = input
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                let (bytes, mime, _filename) = pget!(read_local_media(&path, "image/jpeg").await);
                let upload =
                    pget!(upload_media(&client, bytes, wacore::download::MediaType::Image).await);

                let wa_msg = waproto::whatsapp::Message {
                    image_message: waproto::whatsapp::message::ImageMessage {
                        url: Some(upload.url),
                        direct_path: Some(upload.direct_path),
                        media_key: Some(upload.media_key.to_vec()),
                        file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                        file_sha256: Some(upload.file_sha256.to_vec()),
                        file_length: Some(upload.file_length),
                        mimetype: Some(mime),
                        caption,
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Photo sent to {} via WhatsApp.",
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send photo: {}", e))),
                }
            }

            "send_document" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the document");
                let path = pget!(get_str(&input, "media_path")).to_string();
                let caption = input
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                let (bytes, mime, filename) =
                    pget!(read_local_media(&path, "application/octet-stream").await);
                let upload = pget!(
                    upload_media(&client, bytes, wacore::download::MediaType::Document).await
                );

                let wa_msg = waproto::whatsapp::Message {
                    document_message: waproto::whatsapp::message::DocumentMessage {
                        url: Some(upload.url),
                        direct_path: Some(upload.direct_path),
                        media_key: Some(upload.media_key.to_vec()),
                        file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                        file_sha256: Some(upload.file_sha256.to_vec()),
                        file_length: Some(upload.file_length),
                        mimetype: Some(mime),
                        file_name: Some(filename),
                        caption,
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Document sent to {} via WhatsApp.",
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send document: {}", e))),
                }
            }

            "send_audio" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the audio");
                let path = pget!(get_str(&input, "media_path")).to_string();

                let (bytes, mime, _filename) = pget!(read_local_media(&path, "audio/ogg").await);
                let ptt = crate::channels::whatsapp::voice_note::wants_voice_note(&input);
                let mime = crate::channels::whatsapp::voice_note::voice_note_mimetype(&mime, ptt);
                let upload =
                    pget!(upload_media(&client, bytes, wacore::download::MediaType::Audio).await);

                if ptt && let Err(e) = client.chatstate().send_recording(&jid).await {
                    tracing::warn!(error = %e, "WhatsApp: recording indicator failed");
                }

                let wa_msg = waproto::whatsapp::Message {
                    audio_message: waproto::whatsapp::message::AudioMessage {
                        url: Some(upload.url),
                        direct_path: Some(upload.direct_path),
                        media_key: Some(upload.media_key.to_vec()),
                        file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                        file_sha256: Some(upload.file_sha256.to_vec()),
                        file_length: Some(upload.file_length),
                        mimetype: Some(mime),
                        ptt: Some(ptt),
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                let sent = client.send_message(jid.clone(), wa_msg).await;
                if ptt && let Err(e) = client.chatstate().send_paused(&jid).await {
                    tracing::warn!(error = %e, "WhatsApp: clearing recording indicator failed");
                }
                match sent {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "{} sent to {} via WhatsApp.",
                        if ptt { "Voice note" } else { "Audio" },
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send audio: {}", e))),
                }
            }

            "send_video" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the video");
                let path = pget!(get_str(&input, "media_path")).to_string();
                let caption = input
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                let (bytes, mime, _filename) = pget!(read_local_media(&path, "video/mp4").await);
                let upload =
                    pget!(upload_media(&client, bytes, wacore::download::MediaType::Video).await);

                let wa_msg = waproto::whatsapp::Message {
                    video_message: waproto::whatsapp::message::VideoMessage {
                        url: Some(upload.url),
                        direct_path: Some(upload.direct_path),
                        media_key: Some(upload.media_key.to_vec()),
                        file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                        file_sha256: Some(upload.file_sha256.to_vec()),
                        file_length: Some(upload.file_length),
                        mimetype: Some(mime),
                        caption,
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Video sent to {} via WhatsApp.",
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send video: {}", e))),
                }
            }

            "send_sticker" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the sticker");
                let path = pget!(get_str(&input, "media_path")).to_string();

                let (bytes, mime, _filename) = pget!(read_local_media(&path, "image/webp").await);
                let upload =
                    pget!(upload_media(&client, bytes, wacore::download::MediaType::Sticker).await);

                let wa_msg = waproto::whatsapp::Message {
                    sticker_message: waproto::whatsapp::message::StickerMessage {
                        url: Some(upload.url),
                        direct_path: Some(upload.direct_path),
                        media_key: Some(upload.media_key.to_vec()),
                        file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                        file_sha256: Some(upload.file_sha256.to_vec()),
                        file_length: Some(upload.file_length),
                        mimetype: Some(mime),
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Sticker sent to {} via WhatsApp.",
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send sticker: {}", e))),
                }
            }

            "send_location" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the location");
                let lat = match get_f64(&input, "latitude") {
                    Some(v) => v,
                    None => {
                        return Ok(ToolResult::error(
                            "Missing required 'latitude' parameter.".to_string(),
                        ));
                    }
                };
                let lng = match get_f64(&input, "longitude") {
                    Some(v) => v,
                    None => {
                        return Ok(ToolResult::error(
                            "Missing required 'longitude' parameter.".to_string(),
                        ));
                    }
                };
                let name = input
                    .get("location_name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let address = input
                    .get("location_address")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                let wa_msg = waproto::whatsapp::Message {
                    location_message: waproto::whatsapp::message::LocationMessage {
                        degrees_latitude: Some(lat),
                        degrees_longitude: Some(lng),
                        name,
                        address,
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Location ({}, {}) sent to {} via WhatsApp.",
                        lat, lng, jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send location: {}", e))),
                }
            }

            "send_contact" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the contact card");
                let contact_name = pget!(get_str(&input, "contact_name")).to_string();
                let contact_phone = pget!(get_str(&input, "contact_phone")).to_string();

                let vcard = build_vcard(&contact_name, &contact_phone);
                let wa_msg = waproto::whatsapp::Message {
                    contact_message: waproto::whatsapp::message::ContactMessage {
                        display_name: Some(contact_name.clone()),
                        vcard: Some(vcard),
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                };
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Contact '{}' sent to {} via WhatsApp.",
                        contact_name, jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to send contact: {}", e))),
                }
            }

            "react" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the reaction");
                let msg_id = pget!(get_str(&input, "message_id")).to_string();
                let emoji = input
                    .get("emoji")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let from_me = input
                    .get("from_me")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                let message_key = waproto::whatsapp::MessageKey {
                    remote_jid: Some(jid.to_string()),
                    from_me: Some(from_me),
                    id: Some(msg_id.clone()),
                    ..Default::default()
                };

                let reaction = waproto::whatsapp::message::ReactionMessage {
                    key: message_key.into(),
                    text: if emoji.is_empty() {
                        None
                    } else {
                        Some(emoji.clone())
                    },
                    sender_timestamp_ms: Some(chrono::Utc::now().timestamp_millis()),
                    ..Default::default()
                };

                let reaction_msg = waproto::whatsapp::Message {
                    reaction_message: reaction.into(),
                    ..Default::default()
                };
                match client.send_message(jid, reaction_msg).await {
                    Ok(_) => {
                        if emoji.is_empty() {
                            Ok(ToolResult::success(format!(
                                "Reaction removed from message {} for {}.",
                                msg_id, jid_str
                            )))
                        } else {
                            Ok(ToolResult::success(format!(
                                "Reaction '{}' set on message {} for {}.",
                                emoji, msg_id, jid_str
                            )))
                        }
                    }
                    Err(e) => Ok(ToolResult::error(format!("Failed to send reaction: {}", e))),
                }
            }

            "send_poll" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the poll");
                let question = pget!(get_str(&input, "poll_question")).to_string();
                let opts: Vec<String> = match input.get("poll_options").and_then(|v| v.as_array()) {
                    Some(arr) => arr
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect(),
                    None => {
                        return Ok(ToolResult::error(
                            "Missing required 'poll_options' parameter.".to_string(),
                        ));
                    }
                };
                if opts.len() < 2 {
                    return Ok(ToolResult::error(
                        "'poll_options' must have at least 2 options.".to_string(),
                    ));
                }
                if opts.len() > 12 {
                    return Ok(ToolResult::error(
                        "'poll_options' supports a maximum of 12 options.".to_string(),
                    ));
                }

                let selectable = if input
                    .get("multi_select")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    opts.len() as u32
                } else {
                    1
                };
                match client
                    .polls()
                    .create(jid, &question, &opts, selectable)
                    .await
                {
                    Ok((result, _secret)) => {
                        self.whatsapp_state
                            .polls
                            .remember(result.message_id, opts)
                            .await;
                        Ok(ToolResult::success(format!(
                            "Poll '{}' sent to {} via WhatsApp.",
                            question, jid_str
                        )))
                    }
                    Err(e) => Ok(ToolResult::error(format!("Failed to send poll: {}", e))),
                }
            }

            "typing" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let active = input
                    .get("typing_active")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);

                let result = if active {
                    client.chatstate().send_composing(&jid).await
                } else {
                    client.chatstate().send_paused(&jid).await
                };
                match result {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Typing {} sent to {}.",
                        if active { "composing" } else { "paused" },
                        jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to send typing indicator: {}",
                        e
                    ))),
                }
            }

            "mark_read" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let msg_id = pget!(get_str(&input, "message_id")).to_string();

                let node = wacore_binary::builder::NodeBuilder::new("receipt")
                    .attrs([
                        ("id", msg_id.clone()),
                        ("type", "read".to_string()),
                        ("to", jid.to_string()),
                    ])
                    .build();
                match client.send_node(node).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Message {} marked as read for {}.",
                        msg_id, jid_str
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to mark message as read: {}",
                        e
                    ))),
                }
            }

            "send_buttons" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                gate_send!(self, jid_str, "the button message");
                let body = pget!(get_str(&input, "message")).to_string();
                let labels: Vec<String> = match input.get("buttons").and_then(|v| v.as_array()) {
                    Some(arr) => arr
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .filter(|l| !l.trim().is_empty())
                        .collect(),
                    None => Vec::new(),
                };
                if labels.is_empty() {
                    return Ok(ToolResult::error(
                        "send_buttons needs a non-empty 'buttons' array of labels.".to_string(),
                    ));
                }
                let too_many = labels.len() > interactive::MAX_BUTTONS;
                let buttons: Vec<interactive::Button> = labels
                    .iter()
                    .take(interactive::MAX_BUTTONS)
                    .map(|l| {
                        interactive::Button::new(
                            format!("btn_{}", l.trim().to_lowercase().replace(' ', "_")),
                            l.trim(),
                        )
                    })
                    .collect();
                let wa_msg = interactive::build(
                    &body,
                    input.get("footer").and_then(|v| v.as_str()),
                    &buttons,
                );
                match client.send_message(jid, wa_msg).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Button message sent to {} with {} button(s){}. If the card does not \
                         render on the recipient's phone, that is the #1411 answer: WhatsApp \
                         drops it silently rather than erroring, so a successful send here is \
                         NOT proof it was seen.",
                        jid_str,
                        buttons.len(),
                        if too_many {
                            format!(
                                " ({} dropped; WhatsApp draws at most {})",
                                labels.len() - interactive::MAX_BUTTONS,
                                interactive::MAX_BUTTONS
                            )
                        } else {
                            String::new()
                        }
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to send the button message: {e}"
                    ))),
                }
            }

            "status_update" => {
                let text = input
                    .get("message")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let media_path = input
                    .get("media_path")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if text.is_none() && media_path.is_none() {
                    return Ok(ToolResult::error(
                        "status_update needs 'message' (the text status, or the caption for an \
                         image status) or 'media_path' (a local image file). Nothing was sent."
                            .to_string(),
                    ));
                }
                let (allowlist, pace) = {
                    let wa = &self.config_rx.borrow().channels.whatsapp;
                    (
                        wa.broadcast.allowed_targets.clone(),
                        broadcast::delay(wa.broadcast.min_delay_seconds),
                    )
                };
                let targets: Vec<String> = match input.get("targets").and_then(|v| v.as_array()) {
                    Some(arr) => arr
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect(),
                    None => allowlist.clone(),
                };
                if targets.is_empty() {
                    return Ok(ToolResult::error(
                        "No status recipients. Set channels.whatsapp.broadcast.allowed_targets \
                         in config.toml, or pass 'targets'. An empty allowlist allows nobody on \
                         purpose."
                            .to_string(),
                    ));
                }
                let (allowed, refused) = broadcast::partition(&targets, &allowlist);
                if !refused.is_empty() {
                    return Ok(ToolResult::error(format!(
                        "{} target(s) are not on channels.whatsapp.broadcast.allowed_targets and \
                         NOTHING was sent: {}. Broadcast is opt-in per number; add them to the \
                         config first.",
                        refused.len(),
                        refused
                            .iter()
                            .map(|t| t.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                }
                let mut jids = Vec::with_capacity(allowed.len());
                for target in &allowed {
                    match broadcast::target_jid(target) {
                        Some(jid) => jids.push(jid),
                        None => {
                            return Ok(ToolResult::error(format!(
                                "'{target}' is not a usable phone number; nothing was sent."
                            )));
                        }
                    }
                }
                let (payload, kind) = match media_path {
                    Some(path) => {
                        let (bytes, mime, _filename) =
                            pget!(read_local_media(&path, "image/jpeg").await);
                        if !mime.starts_with("image/") {
                            return Ok(ToolResult::error(format!(
                                "'{path}' is {mime}; a status carries text or an image, and \
                                 nothing was sent."
                            )));
                        }
                        let thumbnail = match make_jpeg_thumbnail(&bytes) {
                            Some(t) => t,
                            None => {
                                return Ok(ToolResult::error(format!(
                                    "'{path}' could not be decoded as an image; nothing was sent."
                                )));
                            }
                        };
                        let upload = pget!(
                            upload_media(&client, bytes, wacore::download::MediaType::Image).await
                        );
                        (
                            StatusPayload::Image {
                                upload: Box::new(upload),
                                thumbnail,
                                caption: text,
                            },
                            format!("image status from {path}"),
                        )
                    }
                    None => (
                        StatusPayload::Text {
                            body: text.unwrap_or_default(),
                        },
                        "text status".to_string(),
                    ),
                };
                let mut sink = LiveStatusSink {
                    tool: self,
                    client: client.as_ref(),
                    payload,
                };
                let outcome = fan_out_status(&mut sink, &jids, pace).await;
                Ok(status_report(&kind, jids.len(), &outcome, pace))
            }

            "list_newsletters" => match client.newsletter().list_subscribed().await {
                Ok(list) if list.is_empty() => Ok(ToolResult::success(
                    "This WhatsApp account follows no newsletters (channels).".to_string(),
                )),
                Ok(list) => Ok(ToolResult::success(format!(
                    "{} newsletter(s):\n{}",
                    list.len(),
                    list.iter()
                        .map(|n| format!("- {} ({})", n.name, n.jid))
                        .collect::<Vec<_>>()
                        .join("\n")
                ))),
                Err(e) => Ok(ToolResult::error(format!(
                    "Failed to list newsletters: {e}"
                ))),
            },

            "create_newsletter" => {
                let allowlist = self
                    .config_rx
                    .borrow()
                    .channels
                    .whatsapp
                    .broadcast
                    .allowed_targets
                    .clone();
                if allowlist.is_empty() {
                    return Ok(ToolResult::error(
                        "Creating a newsletter is a broadcast-surface action and the broadcast \
                         rail is off. Add at least one entry to \
                         channels.whatsapp.broadcast.allowed_targets in config.toml first; an \
                         unconfigured install must not be one tool call away from minting a \
                         channel on the owner's number."
                            .to_string(),
                    ));
                }
                let name = pget!(get_str(&input, "message")).to_string();
                let description = input
                    .get("description")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                match client.newsletter().create(&name, description).await {
                    Ok(meta) => {
                        let invite = match &meta.invite_code {
                            Some(code) => {
                                format!(" Invite link: https://whatsapp.com/channel/{code}.")
                            }
                            None => String::new(),
                        };
                        Ok(ToolResult::success(format!(
                            "Newsletter '{}' created ({}).{invite} Add the JID to \
                             channels.whatsapp.newsletters to have its posts digested, and to \
                             channels.whatsapp.broadcast.allowed_targets to post to it from \
                             here.",
                            meta.name, meta.jid
                        )))
                    }
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to create the newsletter: {e}"
                    ))),
                }
            }

            "post_newsletter" => {
                let raw = pget!(get_str(&input, "newsletter")).to_string();
                let jid = match newsletter_jid(&raw) {
                    Ok(j) => j,
                    Err(reason) => return Ok(ToolResult::error(reason)),
                };
                let allowlist = self
                    .config_rx
                    .borrow()
                    .channels
                    .whatsapp
                    .broadcast
                    .allowed_targets
                    .clone();
                if !broadcast::is_allowed(&raw, &allowlist) {
                    return Ok(ToolResult::error(format!(
                        "'{raw}' is not on channels.whatsapp.broadcast.allowed_targets, so \
                         NOTHING was sent. Broadcast is opt-in per channel; add the JID to the \
                         config first."
                    )));
                }
                let text = input
                    .get("message")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let media_path = input
                    .get("media_path")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let image = match media_path {
                    Some(path) => {
                        let (bytes, mime, _filename) =
                            pget!(read_local_media(&path, "image/jpeg").await);
                        if !mime.starts_with("image/") {
                            return Ok(ToolResult::error(format!(
                                "'{path}' is {mime}; a newsletter post carries text or an \
                                 image, and nothing was sent."
                            )));
                        }
                        let upload = pget!(
                            upload_media(&client, bytes, wacore::download::MediaType::Image).await
                        );
                        Some(waproto::whatsapp::message::ImageMessage {
                            url: Some(upload.url),
                            direct_path: Some(upload.direct_path),
                            media_key: Some(upload.media_key.to_vec()),
                            file_enc_sha256: Some(upload.file_enc_sha256.to_vec()),
                            file_sha256: Some(upload.file_sha256.to_vec()),
                            file_length: Some(upload.file_length),
                            mimetype: Some(mime),
                            ..Default::default()
                        })
                    }
                    None => None,
                };
                let msg = match build_post(text.as_deref(), image) {
                    Ok(m) => m,
                    Err(reason) => return Ok(ToolResult::error(reason)),
                };
                let jid_str = jid.to_string();
                gate_send!(self, jid_str, "the newsletter post");
                match client.send_message(jid, msg).await {
                    Ok(sent) => Ok(ToolResult::success(format!(
                        "Posted to newsletter {jid_str} (message id {}).",
                        sent.message_id
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to post to {jid_str}: {e}"
                    ))),
                }
            }

            "create_label" => {
                let name = pget!(get_str(&input, "message")).to_string();
                let label_id = input
                    .get("label_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        uuid::Uuid::new_v4().to_string()
                    });
                let color = input
                    .get("label_color")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32;
                match client.labels().create_label(&label_id, &name, color).await {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Label '{name}' saved with id {label_id}."
                    ))),
                    Err(e) => Ok(ToolResult::error(format!("Failed to save the label: {e}"))),
                }
            }

            "assign_label" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                let label_id = pget!(get_str(&input, "label_id")).to_string();
                let remove = input
                    .get("remove")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let result = if remove {
                    client.labels().remove_chat_label(&label_id, &jid).await
                } else {
                    client.labels().add_chat_label(&label_id, &jid).await
                };
                match result {
                    Ok(_) => Ok(ToolResult::success(format!(
                        "Label {label_id} {} chat with {jid_str}.",
                        if remove { "removed from" } else { "added to" }
                    ))),
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to update the label on {jid_str}: {e}"
                    ))),
                }
            }

            "block_contact" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                match client.blocking().block(&jid).await {
                    Ok(_) => {
                        tracing::info!(
                            target: "whatsapp",
                            jid = %jid,
                            "blocked contact on owner request (#1487)"
                        );
                        self.whatsapp_state.blocklist.insert(&jid.to_string()).await;
                        Ok(ToolResult::success(format!(
                            "Blocked {} on WhatsApp. Their messages no longer reach the bot.",
                            jid_str
                        )))
                    }
                    Err(e) => Ok(ToolResult::error(format!("Failed to block {jid_str}: {e}"))),
                }
            }

            "unblock_contact" => {
                let (jid, jid_str) = pget!(
                    resolve_jid(
                        &input,
                        &self.whatsapp_state,
                        &self.config_rx,
                        context.session_id
                    )
                    .await
                );
                match client.blocking().unblock(&jid).await {
                    Ok(_) => {
                        tracing::info!(
                            target: "whatsapp",
                            jid = %jid,
                            "unblocked contact on owner request (#1487)"
                        );
                        self.whatsapp_state.blocklist.remove(&jid.to_string()).await;
                        Ok(ToolResult::success(format!(
                            "Unblocked {} on WhatsApp.",
                            jid_str
                        )))
                    }
                    Err(e) => Ok(ToolResult::error(format!(
                        "Failed to unblock {jid_str}: {e}"
                    ))),
                }
            }

            "list_blocked" => match client.blocking().get_blocklist().await {
                Ok(entries) => {
                    let jids: Vec<String> = entries.iter().map(|e| e.jid.to_string()).collect();
                    self.whatsapp_state.blocklist.replace(jids.clone()).await;
                    if jids.is_empty() {
                        return Ok(ToolResult::success(
                            "No blocked contacts on this WhatsApp account.".to_string(),
                        ));
                    }
                    Ok(ToolResult::success(format!(
                        "{} blocked contact(s):\n{}",
                        jids.len(),
                        jids.join("\n")
                    )))
                }
                Err(e) => Ok(ToolResult::error(format!(
                    "Failed to fetch the blocklist: {e}"
                ))),
            },

            unknown => Ok(ToolResult::error(format!(
                "Unknown action '{}'. Valid actions: send, reply, delete, send_photo, \
                 send_document, send_audio, send_video, send_sticker, send_location, \
                 send_contact, react, send_poll, typing, mark_read, block_contact, \
                 unblock_contact, list_blocked, pin, unpin, forward, set_profile_name, \
                 set_profile_status, status_update, list_newsletters, create_newsletter, \
                 post_newsletter, create_label, assign_label, send_buttons",
                unknown
            ))),
        }
    }
}
