pub fn goal_usage_warning() -> String {
    "⚡ `/goal` needs a goal. Set one with `/goal <your goal>` — \
     for example `/goal fix the failing tests and commit`.\n\
     Other actions: `/goal status`, `/goal pause`, `/goal resume`, `/goal clear`."
        .to_string()
}

pub fn goal_command_prompt(args: &str) -> String {
    let args = args.trim();
    format!(
        "[SYSTEM: The user wants to manage their autonomous goal. Call the \
         slash_command tool with command='/goal' and args='{args}'. The value of \
         args selects the action: a free-form description SETS a goal, 'status' \
         checks progress, 'pause' pauses, 'resume' resumes, 'clear' removes it.]"
    )
}

pub fn is_bare(args: &str) -> bool {
    args.trim().is_empty()
}
