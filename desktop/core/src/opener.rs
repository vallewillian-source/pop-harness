use crate::local::paths::ServerPlatform;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenCommand {
    pub program: &'static str,
    pub args: Vec<String>,
}

pub fn open_command(platform: ServerPlatform, target: &str) -> OpenCommand {
    match platform {
        ServerPlatform::Linux => OpenCommand {
            program: "xdg-open",
            args: vec![target.to_string()],
        },
        ServerPlatform::Macos => OpenCommand {
            program: "/usr/bin/open",
            args: vec![target.to_string()],
        },
        ServerPlatform::Windows => OpenCommand {
            program: "explorer.exe",
            args: vec![target.to_string()],
        },
    }
}

pub fn open_command_current(target: &str) -> OpenCommand {
    open_command(ServerPlatform::current(), target)
}

pub fn uses_shell(program: &str) -> bool {
    let lower = program.to_ascii_lowercase();
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(lower.as_str());
    matches!(
        base,
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "fish"
            | "cmd"
            | "cmd.exe"
            | "powershell"
            | "powershell.exe"
            | "pwsh"
            | "pwsh.exe"
    )
}
