use std::path::PathBuf;

pub fn codewhale_home() -> Result<PathBuf, String> {
    phoenix_agent_types::platform::dirs::codewhale_home()
}
