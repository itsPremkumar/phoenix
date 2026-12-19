use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{PhoenixError, RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixTool, PhoenixToolContext};
use phoenix_storage_surrealdb::{GroupEventRow, GroupGraphRepository, GroupMessageRow, GroupRow};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

const MAX_MESSAGE_CHARS: usize = 16_000;
const MAX_HISTORY: usize = 100;
const MAX_MEMBERS: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    action: String,
    #[serde(default = "default_room")]
    room_name: String,
    #[serde(default)]
    sender: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    proposal_id: Option<String>,
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    vote: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    claim_id: Option<String>,
    #[serde(default)]
    subjects: Vec<String>,
    #[serde(default)]
    limit: Option<usize>,
}

fn default_room() -> String {
    "general".into()
}

pub struct GroupChatTool {
    groups: Option<Arc<dyn GroupGraphRepository>>,
}

impl GroupChatTool {
    pub fn new(groups: Option<Arc<dyn GroupGraphRepository>>) -> Self {
        Self { groups }
    }
}

#[async_trait]
impl PhoenixTool for GroupChatTool {
    fn plugin_id(&self) -> &str {
        crate::GroupChatPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "group_chat",
            "Collaborate in owner-scoped multi-agent rooms: list or create rooms, post and read messages, run consensus votes, and coordinate advisory file/task claims.",
            json!({
                "type":"object",
                "additionalProperties":false,
                "properties":{
                    "action":{"type":"string","enum":["list","create","send","history","propose_vote","cast_vote","tally_vote","claim","release","declare_write_set","status"]},
                    "room_name":{"type":"string","minLength":1,"maxLength":128},
                    "sender":{"type":"string","minLength":1,"maxLength":128},
                    "message":{"type":"string","maxLength":16000},
                    "members":{"type":"array","maxItems":64,"items":{"type":"string","minLength":1,"maxLength":128}},
                    "mode":{"type":"string","enum":["mention","moderated","quorum","parallel","round_robin"]},
                    "proposal_id":{"type":"string","maxLength":128},
                    "question":{"type":"string","minLength":1,"maxLength":2000},
                    "vote":{"type":"string","enum":["agree","disagree","amend"]},
                    "subject":{"type":"string","maxLength":1024},
                    "kind":{"type":"string","enum":["file","dir","symbol","task","artifact","requirement"]},
                    "claim_id":{"type":"string","maxLength":128},
                    "subjects":{"type":"array","maxItems":64,"items":{"type":"string","minLength":1,"maxLength":1024}},
                    "limit":{"type":"integer","minimum":1,"maximum":100}
                },
                "required":["action"]
            }),
            RiskLevel::Mutating,
        )
        .with_categories(&["agents", "collaboration", "group_chat"])
        .with_idempotent(false)
        .with_timeout_ms(30_000)
        .with_max_output_bytes(256 * 1024)
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        ToolOutput::error("group_chat requires an authenticated Phoenix invocation context")
    }

    async fn execute_with_context(
        &self,
        value: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(owner_id) = context
            .owner_id
            .as_deref()
            .filter(|owner| !owner.trim().is_empty())
        else {
            return ToolOutput::error("group chat requires an authenticated owner");
        };
        let Some(groups) = self.groups.as_ref() else {
            return ToolOutput::error(
                "group chat requires the configured durable group repository",
            );
        };
        let args: Arguments = match serde_json::from_value(value.clone()) {
            Ok(args) => args,
            Err(error) => {
                return ToolOutput::error(format!("invalid group_chat arguments: {error}"))
            }
        };
        let room_name = args.room_name.trim();
        if room_name.is_empty() || room_name.len() > 128 {
            return ToolOutput::error("room_name must contain 1-128 bytes");
        }
        let sender = args.sender.as_deref().unwrap_or("user").trim();
        if sender.is_empty() || sender.len() > 128 {
            return ToolOutput::error("sender must contain 1-128 bytes");
        }

        let result = match args.action.as_str() {
            "list" => list_rooms(groups, owner_id).await,
            "create" => create_room(groups, owner_id, &args, room_name).await,
            "send" => send_message(groups, owner_id, &args, room_name, sender, context).await,
            "history" => history(groups, owner_id, room_name, args.limit.unwrap_or(20)).await,
            "propose_vote" => propose_vote(groups, owner_id, &args, room_name, sender, context).await,
            "cast_vote" => cast_vote(groups, owner_id, &args, room_name, sender, context).await,
            "tally_vote" => tally_vote(groups, owner_id, &args, room_name).await,
            "claim" => claim(groups, owner_id, &args, room_name, sender, context).await,
            "release" => release(groups, owner_id, &args, room_name, sender, context).await,
            "declare_write_set" => declare_write_set(groups, owner_id, &args, room_name, sender, context).await,
            "status" => status(groups, owner_id, room_name).await,
            _ => Err("action must be list, create, send, history, propose_vote, cast_vote, tally_vote, claim, release, declare_write_set, or status".into()),
        };
        match result {
            Ok(value) => ToolOutput::ok(value.to_string()).with_structured(value),
            Err(error) => ToolOutput::error(error),
        }
    }
}

async fn owner_room(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    name: &str,
) -> Result<GroupRow, String> {
    groups
        .get_group_by_name_for_owner(name, owner)
        .await
        .map_err(storage_error)?
        .ok_or_else(|| "group not found for this owner; create it before use".into())
}

async fn list_rooms(groups: &Arc<dyn GroupGraphRepository>, owner: &str) -> Result<Value, String> {
    let rows = groups
        .list_groups_for_owner(owner, 1000)
        .await
        .map_err(storage_error)?;
    let mut rooms = Vec::with_capacity(rows.len());
    for room in rows {
        let members = groups
            .list_group_members(&room.id)
            .await
            .map_err(storage_error)?;
        // Notices (ACKs, pause notices, failures) are not chat messages and
        // must not inflate the room's message count.
        let (messages, _notices) = split_notices(
            groups
                .list_group_messages(&room.id, 1000)
                .await
                .map_err(storage_error)?,
        );
        rooms.push(json!({
            "name":room.name,
            "id":room.id,
            "mode":room_mode(&room),
            "members":members.iter().filter(|member| member.state == "active").map(|member| member.bot_name.clone()).collect::<Vec<_>>(),
            "message_count":messages.len()
        }));
    }
    Ok(json!({"rooms":rooms}))
}

async fn create_room(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
) -> Result<Value, String> {
    if let Some(existing) = groups
        .get_group_by_name_for_owner(name, owner)
        .await
        .map_err(storage_error)?
    {
        return Ok(
            json!({"created":false,"room":existing.name,"id":existing.id,"mode":room_mode(&existing)}),
        );
    }
    let mode = args.mode.as_deref().unwrap_or("mention");
    if !["mention", "moderated", "quorum", "parallel", "round_robin"].contains(&mode) {
        return Err("mode must be mention, moderated, quorum, parallel, or round_robin".into());
    }
    let mut members = normalize_members(&args.members)?;
    if members.is_empty() {
        members = vec!["architect".into(), "coder".into(), "reviewer".into()];
    }
    let moderator = members.first().cloned();
    let policy =
        json!({"phoenix_group_chat":{"mode":mode,"moderator":moderator,"members":members}})
            .to_string();
    let room = GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: name.to_owned(),
        parent_id: None,
        project_id: None,
        description: Some("Phoenix multi-agent collaboration room".into()),
        state: "active".into(),
        policy,
        owner_id: Some(owner.to_owned()),
        created_at: Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    groups.insert_group(&room).await.map_err(storage_error)?;
    for member in &members {
        groups
            .add_group_member(&room.id, member, None)
            .await
            .map_err(storage_error)?;
    }
    Ok(json!({"created":true,"room":room.name,"id":room.id,"mode":mode,"members":members}))
}

async fn send_message(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    let content = args.message.as_deref().unwrap_or("").trim();
    if content.is_empty() || content.len() > MAX_MESSAGE_CHARS {
        return Err("message must be non-empty and at most 16 KiB".into());
    }
    if sender != "user"
        && !groups
            .is_group_member(&room.id, sender)
            .await
            .map_err(storage_error)?
    {
        return Err("sender must be an active member of the room".into());
    }
    let members = groups
        .list_group_members(&room.id)
        .await
        .map_err(storage_error)?;
    let active_members = members
        .iter()
        .filter(|m| m.state == "active")
        .map(|m| m.bot_name.as_str())
        .collect::<Vec<_>>();
    let next = next_speakers(&room, content, sender, &active_members);
    let message = GroupMessageRow {
        id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()), group_id: room.id.clone(), from_bot: sender.into(),
        to_bot: None, kind: "note".into(), content: content.into(),
        payload: json!({"mode":room_mode(&room),"next_speakers":next,"run_id":context.run_id.as_ref().map(ToString::to_string)}).to_string(),
        correlation_id: context.call_id.clone(), reply_to: None, status: "unread".into(), pinned: false,
        read_at: None, acked_at: None, created_at: Utc::now().to_rfc3339(),
    };
    groups
        .insert_group_message(&message)
        .await
        .map_err(storage_error)?;
    append_event(groups, &room, "message.posted", sender, content, json!({"message_id":message.id,"next_speakers":next,"thread_id":context.thread_id.as_ref().map(ToString::to_string)})).await?;
    crate::live_events::publish_group_message(&room, &message);
    Ok(json!({"message_id":message.id,"room":room.name,"sender":sender,"next_speakers":next}))
}

async fn history(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    name: &str,
    limit: usize,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    let rows = groups
        .list_group_messages(&room.id, limit.clamp(1, MAX_HISTORY))
        .await
        .map_err(storage_error)?;
    let (messages, notices) = split_notices(rows);
    let notices = notices
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "kind": row.kind,
                "content": row.content,
                "to": row.to_bot,
                "reply_to": row.reply_to,
                "at": row.created_at,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"room":room.name,"messages":messages,"notices":notices}))
}

/// Split stored room rows into the chat transcript and its system notices
/// (ACKs, pause notices, turn failures). A notice is never a chat message.
fn split_notices(rows: Vec<GroupMessageRow>) -> (Vec<GroupMessageRow>, Vec<GroupMessageRow>) {
    rows.into_iter()
        .partition(|row| !crate::bot_turns::is_system_notice(&row.kind))
}

async fn propose_vote(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    if !groups
        .is_group_member(&room.id, sender)
        .await
        .map_err(storage_error)?
    {
        return Err("proposer must be an active room member".into());
    }
    let question = args.question.as_deref().unwrap_or("").trim();
    if question.is_empty() || question.len() > 2000 {
        return Err("question must contain 1-2000 bytes".into());
    }
    let proposal_id = format!("gprop_{}", uuid::Uuid::now_v7().simple());
    append_event(groups, &room, "vote.proposed", sender, question, json!({"proposal_id":proposal_id,"thread_id":context.thread_id.as_ref().map(ToString::to_string)})).await?;
    Ok(json!({"proposal_id":proposal_id,"room":room.name,"question":question,"status":"open"}))
}

async fn cast_vote(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    if !groups
        .is_group_member(&room.id, sender)
        .await
        .map_err(storage_error)?
    {
        return Err("voter must be an active room member".into());
    }
    let proposal_id = args.proposal_id.as_deref().unwrap_or("").trim();
    let vote = args.vote.as_deref().unwrap_or("");
    if proposal_id.is_empty() {
        return Err("proposal_id is required".into());
    }
    if !["agree", "disagree", "amend"].contains(&vote) {
        return Err("vote must be agree, disagree, or amend".into());
    }
    let events = groups
        .list_group_events(&room.id, 10_000)
        .await
        .map_err(storage_error)?;
    let proposal_exists = events.iter().any(|event| {
        event.kind == "vote.proposed"
            && event_payload(event)
                .get("proposal_id")
                .and_then(Value::as_str)
                == Some(proposal_id)
    });
    if !proposal_exists {
        return Err("proposal was not found in this room".into());
    }
    let already_voted = events.iter().any(|event| {
        event.kind == "vote.cast"
            && event.actor.as_deref() == Some(sender)
            && event_payload(event)
                .get("proposal_id")
                .and_then(Value::as_str)
                == Some(proposal_id)
    });
    if already_voted {
        return Err("member has already voted on this proposal".into());
    }
    append_event(groups, &room, "vote.cast", sender, vote, json!({"proposal_id":proposal_id,"vote":vote,"thread_id":context.thread_id.as_ref().map(ToString::to_string)})).await?;
    Ok(json!({"proposal_id":proposal_id,"voter":sender,"vote":vote,"recorded":true}))
}

async fn tally_vote(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    let proposal_id = args.proposal_id.as_deref().unwrap_or("").trim();
    if proposal_id.is_empty() {
        return Err("proposal_id is required".into());
    }
    let events = groups
        .list_group_events(&room.id, 10_000)
        .await
        .map_err(storage_error)?;
    if !events.iter().any(|event| {
        event.kind == "vote.proposed"
            && event_payload(event)
                .get("proposal_id")
                .and_then(Value::as_str)
                == Some(proposal_id)
    }) {
        return Err("proposal was not found in this room".into());
    }
    let mut counts = json!({"agree":0,"disagree":0,"amend":0});
    let mut voters = std::collections::HashSet::new();
    for event in events.iter().filter(|event| event.kind == "vote.cast") {
        let payload = event_payload(event);
        if payload.get("proposal_id").and_then(Value::as_str) != Some(proposal_id) {
            continue;
        }
        if let (Some(actor), Some(choice)) = (
            event.actor.as_deref(),
            payload.get("vote").and_then(Value::as_str),
        ) {
            if voters.insert(actor.to_owned()) {
                counts[choice] = json!(counts[choice].as_u64().unwrap_or(0) + 1);
            }
        }
    }
    let eligible = groups
        .list_group_members(&room.id)
        .await
        .map_err(storage_error)?
        .iter()
        .filter(|member| member.state == "active")
        .count();
    let total = voters.len();
    let agrees = counts["agree"].as_u64().unwrap_or(0) as usize;
    Ok(
        json!({"proposal_id":proposal_id,"agree":agrees,"disagree":counts["disagree"],"amend":counts["amend"],"total_votes":total,"eligible":eligible,"ratio":if total == 0 {0.0} else {agrees as f64 / total as f64},"status":if total >= eligible && eligible > 0 {"complete"} else {"open"}}),
    )
}

async fn claim(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    if !groups
        .is_group_member(&room.id, sender)
        .await
        .map_err(storage_error)?
    {
        return Err("claimant must be an active room member".into());
    }
    let subject = args.subject.as_deref().unwrap_or("").trim();
    let kind = args.kind.as_deref().unwrap_or("file");
    if subject.is_empty() || subject.len() > 1024 {
        return Err("subject must contain 1-1024 bytes".into());
    }
    if !["file", "dir", "symbol", "task", "artifact", "requirement"].contains(&kind) {
        return Err("invalid claim kind".into());
    }
    let id = format!("gclm_{}", uuid::Uuid::now_v7().simple());
    groups
        .claim_group_resource(&id, &room.id, sender, subject, Some(kind))
        .await
        .map_err(storage_error)?;
    append_event(groups, &room, "claim.opened", sender, subject, json!({"claim_id":id,"kind":kind,"run_id":context.run_id.as_ref().map(ToString::to_string)})).await?;
    Ok(
        json!({"claim_id":id,"room":room.name,"owner":sender,"kind":kind,"subject":subject,"advisory":true}),
    )
}

async fn release(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    let id = args.claim_id.as_deref().unwrap_or("").trim();
    if id.is_empty() {
        return Err("claim_id is required".into());
    }
    let claims = groups
        .list_group_claims(&room.id)
        .await
        .map_err(storage_error)?;
    let Some(claim) = claims
        .into_iter()
        .find(|claim| claim.id == id && claim.bot_name == sender && claim.state == "held")
    else {
        return Err("active claim was not found for this room member".into());
    };
    let released = groups
        .release_group_claim(&room.id, &claim.resource)
        .await
        .map_err(storage_error)?;
    if !released {
        return Err("claim could not be released".into());
    }
    append_event(
        groups,
        &room,
        "claim.released",
        sender,
        &claim.resource,
        json!({"claim_id":id,"run_id":context.run_id.as_ref().map(ToString::to_string)}),
    )
    .await?;
    Ok(json!({"claim_id":id,"released":true}))
}

async fn declare_write_set(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    args: &Arguments,
    name: &str,
    sender: &str,
    context: &PhoenixToolContext,
) -> Result<Value, String> {
    if args.subjects.is_empty() || args.subjects.len() > 64 {
        return Err("subjects must contain 1-64 entries".into());
    }
    let room = owner_room(groups, owner, name).await?;
    if !groups
        .is_group_member(&room.id, sender)
        .await
        .map_err(storage_error)?
    {
        return Err("claimant must be an active room member".into());
    }
    let mut ids = Vec::new();
    for subject in &args.subjects {
        let subject = subject.trim();
        if subject.is_empty() || subject.len() > 1024 {
            return Err("each subject must contain 1-1024 bytes".into());
        }
        let id = format!("gclm_{}", uuid::Uuid::now_v7().simple());
        groups
            .claim_group_resource(&id, &room.id, sender, subject, Some("file"))
            .await
            .map_err(storage_error)?;
        ids.push(id);
    }
    append_event(groups, &room, "claim.write_set_declared", sender, "write set declared", json!({"claim_ids":ids,"subjects":args.subjects,"run_id":context.run_id.as_ref().map(ToString::to_string)})).await?;
    Ok(json!({"claims":ids,"count":args.subjects.len(),"advisory":true}))
}

async fn status(
    groups: &Arc<dyn GroupGraphRepository>,
    owner: &str,
    name: &str,
) -> Result<Value, String> {
    let room = owner_room(groups, owner, name).await?;
    let members = groups
        .list_group_members(&room.id)
        .await
        .map_err(storage_error)?;
    let claims = groups
        .list_group_claims(&room.id)
        .await
        .map_err(storage_error)?;
    let active = claims
        .iter()
        .filter(|claim| claim.state == "held")
        .collect::<Vec<_>>();
    Ok(
        json!({"room":room.name,"mode":room_mode(&room),"members":members,"active_claims":active,"claim_count":active.len()}),
    )
}

async fn append_event(
    groups: &Arc<dyn GroupGraphRepository>,
    room: &GroupRow,
    kind: &str,
    actor: &str,
    message: &str,
    payload: Value,
) -> Result<(), String> {
    let event = GroupEventRow {
        id: format!("gevt_{}", uuid::Uuid::now_v7().simple()),
        group_id: room.id.clone(),
        seq: 0,
        kind: kind.into(),
        actor: Some(actor.into()),
        message: Some(message.into()),
        payload: payload.to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    groups
        .append_group_event(&event)
        .await
        .map_err(storage_error)?;
    Ok(())
}

fn normalize_members(values: &[String]) -> Result<Vec<String>, String> {
    if values.len() > MAX_MEMBERS {
        return Err("a room can contain at most 64 requested members".into());
    }
    let mut members = Vec::new();
    for value in values {
        let value = value.trim().to_lowercase();
        if value.is_empty() || value.len() > 128 {
            return Err("member names must contain 1-128 bytes".into());
        }
        if !members.contains(&value) {
            members.push(value);
        }
    }
    Ok(members)
}

fn room_mode(room: &GroupRow) -> String {
    serde_json::from_str::<Value>(&room.policy)
        .ok()
        .and_then(|value| {
            value
                .pointer("/phoenix_group_chat/mode")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "mention".into())
}

fn next_speakers(room: &GroupRow, content: &str, sender: &str, members: &[&str]) -> Vec<String> {
    let mode = room_mode(room);
    match mode.as_str() {
        "parallel" | "quorum" => members
            .iter()
            .filter(|member| **member != sender)
            .map(|member| (*member).to_owned())
            .collect(),
        "round_robin" if !members.is_empty() => {
            let index = members
                .iter()
                .position(|member| *member == sender)
                .unwrap_or(0);
            vec![members[(index + 1) % members.len()].to_owned()]
        }
        "moderated" => {
            let policy = serde_json::from_str::<Value>(&room.policy).unwrap_or(Value::Null);
            let moderator = policy
                .pointer("/phoenix_group_chat/moderator")
                .and_then(Value::as_str)
                .unwrap_or_else(|| members.first().copied().unwrap_or(""));
            if sender != moderator {
                if !moderator.is_empty() {
                    vec![moderator.to_owned()]
                } else {
                    Vec::new()
                }
            } else {
                let invited = members
                    .iter()
                    .filter(|member| {
                        **member != sender
                            && content
                                .to_lowercase()
                                .contains(&format!("@{}", member.to_lowercase()))
                    })
                    .map(|member| (*member).to_owned())
                    .collect::<Vec<_>>();
                if invited.is_empty() {
                    members
                        .iter()
                        .find(|member| **member != sender)
                        .map(|member| vec![(*member).to_owned()])
                        .unwrap_or_else(|| vec![sender.to_owned()])
                } else {
                    invited
                }
            }
        }
        _ => {
            let lower = content.to_lowercase();
            let mentioned = members
                .iter()
                .filter(|member| {
                    **member != sender && lower.contains(&format!("@{}", member.to_lowercase()))
                })
                .map(|member| (*member).to_owned())
                .collect::<Vec<_>>();
            if mentioned.is_empty() && sender == "user" {
                policy_moderator(room, members).into_iter().collect()
            } else {
                mentioned
            }
        }
    }
}

fn policy_moderator(room: &GroupRow, members: &[&str]) -> Option<String> {
    serde_json::from_str::<Value>(&room.policy)
        .ok()
        .and_then(|value| {
            value
                .pointer("/phoenix_group_chat/moderator")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| members.first().map(|member| (*member).to_owned()))
}

fn event_payload(event: &GroupEventRow) -> Value {
    serde_json::from_str(&event.payload).unwrap_or(Value::Null)
}
fn storage_error(error: PhoenixError) -> String {
    format!("group chat storage operation failed: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, kind: &str) -> GroupMessageRow {
        GroupMessageRow {
            id: id.into(),
            group_id: "grp_a".into(),
            from_bot: "system".into(),
            to_bot: None,
            kind: kind.into(),
            content: format!("{kind} row"),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: None,
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn system_notices_are_split_out_of_the_history() {
        let (messages, notices) = split_notices(vec![
            row("m1", "note"),
            row("ack", "system_ack"),
            row("fail", "bot_turn_failed"),
            row("state", "system_notice"),
            row("m2", "bot_reply"),
        ]);
        assert_eq!(
            messages
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["m1", "m2"]
        );
        assert_eq!(
            notices
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["ack", "fail", "state"]
        );
    }
}
