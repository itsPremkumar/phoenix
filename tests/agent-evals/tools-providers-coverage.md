# Tools and provider replay coverage

Generated from source inventories (tools: 196 names; providers/formats: 60 identifiers). Every source-derived name is either mapped to a case below or listed as an explicit GAP. A GAP is **not** coverage.

## Tools (handlers.rs + registries)

| Case | Family | Tools in case | Status |
| --- | --- | --- | --- |
| TOOL-001-filesystem | filesystem | fs_read, fs_list_dir, fs_write, fs_mkdir, fs_copy, apply_patch, fs_find, fs_grep, fs_stat, fs_move, fs_delete, fs_checksum, view_image, project_files_manage, code_index | case JSON |
| TOOL-002-shell-code | shell-code | shell_exec, exec_command, write_stdin, request_permissions, process_manage, auto_test_and_repair, execute_code, code_mode | case JSON |
| TOOL-003-web-browser | web-browser | web_search, web_extract, web_crawl, web_archive, web_sources, web_browse, web_scrape, deep_research, browser_navigate, browser_click, browser_type, browser_extract, browser_screenshot, browser_history, browser_close, browser_snapshot, browser_scroll, browser_back, browser_press, browser_get_images, browser_console, browser_dialog, browser_cdp, browser_content, browser_eval, browser_find, browser_wait, browser | case JSON |
| TOOL-004-memory | memory | memory_read, memory_write, memory_search, memory_tree, memory_forget, memory_outcome, memory_belief, memory_experience, memory_consequence, memory_preference, memory_ground_claim, memory_remember, memory_recall, memory_context, memory_reflect, memory_inspect, memory_upload, memory_block_read, memory_block_write, message_search, bot_work_journal | case JSON |
| TOOL-005-messaging | messaging | send_message, list_agents, session_search, message_agent, agent_inbox, acknowledge_agent_message, group_chat, messages_room_manage, phoenix_link_send, phoenix_link_inbox, phoenix_link_broadcast | case JSON |
| TOOL-006-agent-delegation | agent-delegation | delegate_task, list_subagents, collect_subagent, delegate_to_<bot>, transfer_to_<bot>, spawn_subagent_to_<bot>, interrupt_agent, route_to_best_agent, clarify, report_progress, propose_bot_profile, propose_skill, workforce_roster_query, bot_fleet_manage, forge_specialist_bot, superagent_route, superagent_reply, superagent_eval, superagent_eval_decide, superagent_eval_read, superagent_ticket_note, superagent_ticket_retry, superagent_ticket_status, superagent_trigger_requeue, superagent_worker_ack, superagent_worker_attention, superagent_worker_follow, superagent_worker_handback, superagent_worker_report, superagent_worker_unrelated, switch_mode | case JSON |
| TOOL-007-kanban-projects | kanban-projects | kanban_list, kanban_show, kanban_create, kanban_comment, kanban_heartbeat, kanban_request_review, kanban_request_changes, kanban_block, kanban_unblock, kanban_link, kanban_attach, kanban_attach_url, kanban_attachments, kanban_board_manage, project_manage, project_files_manage, company_os_manage, workspace_ops | case JSON |
| TOOL-008-calendar-scheduling | calendar-scheduling | cronjob_manage, cron_manage, automation_manage | case JSON |
| TOOL-009-media-voice | media-voice | image_generate, vision_analyze, text_to_speech, transcribe_audio, synthesize_speech, computer_observe, computer_act, pdf_to_images, remote_scorer | case JSON |
| TOOL-010-system-config | system-config | skill, skill_manage, load_brain_file, capability, checkpoint, mixture, council, tool_search, tool_describe, tool_call, update_plan, governance_estop_status, proactive_attention_set, proactive_feedback_record, proactive_inbox_query, batch_task | case JSON |
| TOOL-011-mcp-integrations | mcp-integrations | mcp.<server>.<tool>, mcp_register(server), trusted_tool, shadow_tool (must not be registered) | case JSON |
| TOOL-012-data-analysis | data-analysis | text_base64, text_hash, text_json_query, text_regex, time_now, uuid_generate, url_inspect, graph_query, graph_ingest, graph_compute, graph_of_thoughts, code_graph, parse_document, generate_document, context_history, context_history_search, context_window_read | case JSON |

## Providers / formats

| Case | Family | Provider identifiers in case | Status |
| --- | --- | --- | --- |
| PROV-001-openai-compatible | openai-compatible | module:openai_completions, module:openai_responses, module:azure_openai_responses, module:openai_codex_responses, module:openai_responses_shared, module:openai_responses_stream, module:openai_responses_hooks, module:simple_options, module:transform_messages, module:usage_guard, module:opencode_headers, api:openai-completions, api:openai-responses, api:azure-openai-responses, api:openai-codex-responses, format:openai, format:openai_responses, model-provider:openai, model-provider:openai_compatible, model-provider:openai_live, model-provider:azure_foundry | case JSON |
| PROV-002-anthropic | anthropic | module:anthropic, api:anthropic-messages, format:anthropic, model-provider:anthropic | case JSON |
| PROV-003-google | google | module:google, module:google_shared, module:google_stream, module:google_vertex, api:google-generative-ai, api:google-vertex, format:google, model-provider:google | case JSON |
| PROV-004-bedrock-vertex | bedrock-vertex | module:bedrock, api:bedrock-converse-stream, api:google-vertex, module:faux | case JSON |
| PROV-005-local-ollama | local-ollama | format:ollama, model-provider:ollama, model-provider:local_inference, module:faux | case JSON |
| PROV-006-other | other | module:mistral, api:mistral-conversations, format:databricks, format:snowflake, model-provider:api_client, model-provider:browser_live_transport, model-provider:databricks, model-provider:databricks_auth, model-provider:databricks_v2, model-provider:decision, model-provider:declarative, model-provider:declarative_loader, model-provider:http_status, model-provider:live, model-provider:live_transport_websocket, model-provider:live_voice_provider, model-provider:mod, model-provider:openai_live_voice_provider, model-provider:openrouter, model-provider:openrouter_format, model-provider:snowflake, model-provider:typesafe | case JSON |

Note: `model-provider:mod` is the module-index file `providers/mod.rs`, not a distinct provider implementation; it is listed because the inventory derives identifiers from implementation filenames.

## GAP list (source-derived, not covered by a case)

These names were found by the inventory scan but are test fixtures, policy/telemetry examples or runtime-generated patterns. They are recorded explicitly so nothing is silently omitted. No coverage is claimed for them.

- GAP: `blocking_test` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `blocking_tool` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `bundle_echo` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `context_aware_tool` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `counting_test` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `counting_tool` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `dangerous_no_args` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `dangerous_test` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `echo` — test-only fixture, not a production builtin tool; source: crates/contracts/phoenix-agent-types-platform/src/platform/process.rs, crates/contracts/phoenix-agent-types-platform/src/platform/terminal.rs, crates/contracts/phoenix-agent-types-platform/src/platform/windows_pipe.rs. Do not count as implemented coverage.
- GAP: `http_request` — policy-rule example in security code, not a registered tool; source: crates/platform/security/phoenix-security/src/policy.rs, crates/plugins/models/phoenix-model-providers/src/providers/openai_live.rs, crates/plugins/tools/phoenix-browser/src/browser.rs. Do not count as implemented coverage.
- GAP: `network_probe` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `plugin_echo` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `privileged_test` — test-only fixture, not a production builtin tool; source: crates/plugins/tools/phoenix-tools/src/lib.rs. Do not count as implemented coverage.
- GAP: `read` — policy-rule example in security code, not a registered tool; source: crates/contracts/phoenix-agent-types-incident/src/incident/classify.rs, crates/contracts/phoenix-agent-types-platform/src/platform/process.rs, crates/contracts/phoenix-agent-types-platform/src/platform/terminal.rs. Do not count as implemented coverage.
- GAP: `rm` — policy-rule example in security code, not a registered tool; source: crates/contracts/phoenix-agent-types-incident/src/incident/anomaly.rs, crates/contracts/phoenix-agent-types-incident/src/incident/classify.rs, crates/contracts/phoenix-agent-types-incident/src/incident/mod.rs. Do not count as implemented coverage.
- GAP: `safe_test` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.
- GAP: `smuggled` — test-only fixture, not a production builtin tool; source: crates/plugins/agents/phoenix-agent/src/middleware.rs, crates/plugins/learning/phoenix-learning/src/learn.rs, crates/plugins/scheduling/phoenix-workflow/src/fleet_exact.rs. Do not count as implemented coverage.
- GAP: `trusted` — policy-rule example in security code, not a registered tool; source: crates/contracts/phoenix-provider-contracts/src/cost.rs, crates/hosts/phoenix-api-company-enterprise/src/enterprise_releases.rs, crates/hosts/phoenix-api-company-workforce/src/workforce.rs. Do not count as implemented coverage.
- GAP: `write_marker` — test-only fixture, not a production builtin tool; source: crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs, crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs, crates/plugins/agents/phoenix-agent/src/lib.rs. Do not count as implemented coverage.

- GAP: `a_tool_with_an_unrelated_name` — ToolSpec test fixture in crates/plugins/agents/phoenix-agent/src/lib.rs. No production coverage.
- GAP: `search_anything` — ToolSpec test fixture in crates/plugins/agents/phoenix-agent/src/lib.rs. No production coverage.
- GAP: `t` — ToolSpec test fixture in crates/kernel/phoenix-core/src/tool.rs. No production coverage.

## Verification

Run `node --test tests/agent-evals/**/*.test.mjs` and check the subset reported by `tools-providers.test.mjs`.
