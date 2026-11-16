use anyhow::Result;

pub trait ClientSettings: Send + Sync {
    fn harness_refinements(&self) -> bool {
        true
    }
    fn set_harness_refinements(&self, _enabled: bool) -> Result<()> {
        anyhow::bail!("Harness refinement settings are unavailable")
    }

    fn compaction_threshold_percent(&self) -> f64;
    fn set_compaction_threshold_percent(&self, percent: f64) -> Result<()>;
    fn theme(&self) -> Option<String>;
    fn set_theme(&self, theme: &str) -> Result<()>;
    fn show_images(&self) -> bool;
    fn set_show_images(&self, enabled: bool) -> Result<()>;
    fn clear_on_shrink(&self) -> bool;
    fn set_clear_on_shrink(&self, enabled: bool) -> Result<()>;
    fn show_terminal_progress(&self) -> bool;
    fn set_show_terminal_progress(&self, enabled: bool) -> Result<()>;
    fn image_auto_resize(&self) -> bool;
    fn set_image_auto_resize(&self, enabled: bool) -> Result<()>;
    fn block_images(&self) -> bool;
    fn set_block_images(&self, blocked: bool) -> Result<()>;
    fn image_model(&self) -> Option<String>;
    fn enable_skill_commands(&self) -> bool;
    fn set_enable_skill_commands(&self, enabled: bool) -> Result<()>;
    fn enable_builtin_skills(&self) -> bool;
    fn set_enable_builtin_skills(&self, enabled: bool) -> Result<()>;
    fn show_hardware_cursor(&self) -> bool;
    fn set_show_hardware_cursor(&self, enabled: bool) -> Result<()>;
    fn editor_padding_x(&self) -> u64;
    fn set_editor_padding_x(&self, padding: u64) -> Result<()>;
    fn autocomplete_max_visible(&self) -> u64;
    fn set_autocomplete_max_visible(&self, max_visible: u64) -> Result<()>;
    fn quiet_startup(&self) -> bool;
    fn set_quiet_startup(&self, quiet: bool) -> Result<()>;
    fn idle_eviction_minutes(&self) -> String;
    fn set_idle_eviction_minutes(&self, value: &str) -> Result<()>;
    fn mermaid_rendering_mode(&self) -> String;
    fn set_mermaid_rendering_mode(&self, mode: &str) -> Result<()>;
    fn tree_filter_mode(&self) -> String;
    fn set_tree_filter_mode(&self, mode: &str) -> Result<()>;
    fn default_service_tier(&self) -> String;
    fn set_default_service_tier(&self, tier: &str) -> Result<()>;
    fn factory_enabled(&self) -> bool;
    fn set_factory_enabled(&self, enabled: bool) -> Result<()>;
    fn chat_detail(&self) -> String;
    fn set_chat_detail(&self, detail: &str) -> Result<()>;
    fn warnings_anthropic_extra_usage(&self) -> bool;
    fn set_warnings_anthropic_extra_usage(&self, enabled: bool) -> Result<()>;
    fn update_channel(&self) -> Option<String>;
    fn set_update_channel(&self, channel: &str) -> Result<()>;
    fn effective_update_channel(&self, version: &str) -> String;
    fn telemetry_status(&self) -> String;
    fn set_telemetry_enabled(&self, enabled: bool) -> Result<String>;
    #[must_use]
    fn telemetry_notice_due(&self) -> bool {
        false
    }
    fn set_telemetry_notice_shown(&self) -> Result<()> {
        Ok(())
    }
}
