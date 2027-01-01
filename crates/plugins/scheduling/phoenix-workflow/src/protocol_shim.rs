pub mod fleet {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ShellCeiling {
        None,
        ReadOnly,
        Full,
    }

    impl ShellCeiling {
        #[must_use]
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::None => "none",
                Self::ReadOnly => "read_only",
                Self::Full => "full",
            }
        }

        #[must_use]
        pub fn min_with(self, other: Self) -> Self {
            if self <= other {
                self
            } else {
                other
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PermissionCeiling {
        pub write: bool,
        #[serde(alias = "network")]
        pub network_tool: bool,
        pub shell: ShellCeiling,
        pub delegation_depth: u32,
        pub tools: bool,
    }

    impl PermissionCeiling {
        pub const ROUTER: Self = Self {
            write: false,
            network_tool: false,
            shell: ShellCeiling::None,
            delegation_depth: 0,
            tools: false,
        };

        pub fn preset(name: &str) -> Option<Self> {
            let base = |write, network_tool, shell, delegation_depth| Self {
                write,
                network_tool,
                shell,
                delegation_depth,
                tools: true,
            };
            match name.trim().to_ascii_lowercase().as_str() {
                "none" => Some(Self::ROUTER),
                "analyst" => Some(base(false, false, ShellCeiling::None, 0)),
                "read_only" | "readonly" => Some(base(false, false, ShellCeiling::ReadOnly, 0)),
                "tester" | "verifier" => Some(base(false, false, ShellCeiling::Full, 0)),
                "read_write" | "readwrite" => Some(base(true, false, ShellCeiling::Full, 0)),
                "full" => Some(base(true, true, ShellCeiling::Full, 1)),
                _ => None,
            }
        }

        #[must_use]
        pub fn clamp_to(self, session: Self) -> Self {
            Self {
                write: self.write && session.write,
                network_tool: self.network_tool && session.network_tool,
                shell: self.shell.min_with(session.shell),
                delegation_depth: self.delegation_depth.min(session.delegation_depth),
                tools: self.tools && session.tools,
            }
        }
    }

    impl Default for PermissionCeiling {
        fn default() -> Self {
            Self::preset("read_only").expect("read_only is a known preset")
        }
    }
}
