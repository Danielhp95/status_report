//! Where the pane lives: today a tmux pane or a bare terminal. This module is the only
//! code that knows tmux exists. Opening the pane (`cli::open`), reaching the outer
//! terminal through it (passthrough), and asking whether the pane is on screen all go
//! through here, so a different host (no multiplexer, or a rex block) replaces this
//! module and nothing else.

use std::process::{Command, Output};

pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Clone, Debug, PartialEq)]
pub enum Host {
    /// Inside tmux; `pane` is `$TMUX_PANE` when known.
    Tmux { pane: Option<String> },
    /// Straight in a terminal.
    Bare,
}

impl Host {
    pub fn detect(env: Env) -> Host {
        if env("TMUX").is_some_and(|v| !v.is_empty()) { Host::Tmux { pane: env("TMUX_PANE").filter(|p| !p.is_empty()) } } else { Host::Bare }
    }

    pub fn is_tmux(&self) -> bool {
        matches!(self, Host::Tmux { .. })
    }

    /// An escape sequence for the outer terminal, wrapped so the host lets it through
    /// (tmux needs `allow-passthrough on`).
    pub fn passthrough(&self, seq: &str) -> String {
        match self {
            Host::Tmux { .. } => format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b")),
            Host::Bare => seq.to_string(),
        }
    }

    /// Whether what this pane writes reaches the terminal now: tmux passes escapes on
    /// only from a pane on screen in an attached session.
    pub fn visible(&self) -> bool {
        match self {
            Host::Tmux { pane } => {
                let mut args = vec!["display", "-p"];
                if let Some(p) = pane {
                    args.extend(["-t", p.as_str()]);
                }
                args.push("#{window_active} #{session_attached}");
                match tmux::run(&args) {
                    Some(o) if o.status.success() => tmux::visible_from(&String::from_utf8_lossy(&o.stdout)),
                    _ => true,
                }
            }
            Host::Bare => true,
        }
    }

    /// The outer terminal's name (`xterm-kitty`): tmux hides it behind its own TERM.
    pub fn terminal(&self, env: Env) -> Option<String> {
        match self {
            Host::Tmux { .. } => tmux::format("#{client_termname}"),
            Host::Bare => env("TERM"),
        }
    }

    /// Cell height / cell width in pixels, for keeping a picture's shape.
    pub fn cell_ratio(&self) -> Option<f64> {
        tty_cell_ratio().or_else(|| match self {
            Host::Tmux { .. } => tmux::format("#{client_cell_width}x#{client_cell_height}").and_then(|s| {
                let (w, h) = s.split_once('x')?;
                let (w, h): (f64, f64) = (w.parse().ok()?, h.parse().ok()?);
                (w > 0.0 && h > 0.0).then_some(h / w)
            }),
            Host::Bare => None,
        })
    }
}

impl Host {
    /// The tmux command that gives focus back to the pane used before this one.
    pub fn last_pane_args(&self) -> Option<Vec<String>> {
        match self {
            Host::Tmux { pane } => {
                let mut a = vec!["last-pane".to_string()];
                if let Some(p) = pane {
                    a.extend(["-t".into(), p.clone()]);
                }
                Some(a)
            }
            Host::Bare => None,
        }
    }

    /// The tmux command that shows `command` (its words quoted for tmux's shell) in a
    /// popup over the session, titled `title`; `back` first gives focus back to the pane
    /// used before this one, so it is there when the popup closes.
    pub fn popup_args(&self, command: &[String], title: &str, back: bool) -> Option<Vec<String>> {
        let Host::Tmux { pane } = self else { return None };
        let mut a = Vec::new();
        if back {
            a.extend(self.last_pane_args()?);
            a.push(";".into());
        }
        a.extend(["display-popup", "-E", "-w", "90%", "-h", "90%"].map(String::from));
        if let Some(p) = pane {
            a.extend(["-t".into(), p.clone()]);
        }
        // a title is a tmux format: `#` is doubled to stay a `#`
        let title: String = title.chars().filter(|c| !c.is_control()).collect();
        a.extend(["-T".into(), format!(" {} ", title.replace('#', "##"))]);
        a.push(command.iter().map(|w| crate::open::shell_quote(w)).collect::<Vec<_>>().join(" "));
        Some(a)
    }

    /// The tmux command that takes the user's terminal to a pane, wherever it is.
    pub fn go_args(&self, pane: &str) -> Option<Vec<String>> {
        let id = pane.strip_prefix('%').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        (self.is_tmux() && id).then(|| ["switch-client", "-t", pane].map(String::from).to_vec())
    }

    /// The tmux window this pane is in now, by its id: that outlives the pane.
    pub fn window(&self) -> Option<String> {
        let Host::Tmux { pane: Some(p) } = self else { return None };
        let out = tmux::run(&["display", "-p", "-t", p, "#{window_id}"])?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|w| w.starts_with('@'))
    }

    /// The tmux command that sets a window's option `@agent_status`, for the user's own
    /// `window-status-format` to show; an empty word takes it away.
    pub fn window_args(window: &str, word: &str) -> Vec<String> {
        let mut a = ["set-option", "-w", "-t", window].map(String::from).to_vec();
        if word.is_empty() {
            a.push("-u".into());
        }
        a.push("@agent_status".into());
        a.extend((!word.is_empty()).then(|| word.to_string()));
        a
    }

    /// The tmux command that puts `text` in a buffer and on the terminal's clipboard.
    pub fn copy_args(&self, text: &str) -> Option<Vec<String>> {
        self.is_tmux().then(|| ["set-buffer", "-w", "--", text].map(String::from).to_vec())
    }

    /// The session's environment as tmux keeps it now (it follows the client that
    /// attached last): `Some(value)`, or `None` for a variable tmux removed.
    pub fn session_env(&self) -> Vec<(String, Option<String>)> {
        let Host::Tmux { pane } = self else { return Vec::new() };
        let mut args = vec!["show-environment"];
        if let Some(p) = pane {
            args.extend(["-t", p.as_str()]);
        }
        match tmux::run(&args) {
            Some(o) if o.status.success() => tmux::parse_env(&String::from_utf8_lossy(&o.stdout)),
            _ => Vec::new(),
        }
    }
}

fn tty_cell_ratio() -> Option<f64> {
    // SAFETY: TIOCGWINSZ fills a winsize; a failed call leaves it zeroed.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    (ok && ws.ws_xpixel > 0 && ws.ws_ypixel > 0 && ws.ws_col > 0 && ws.ws_row > 0)
        .then(|| (ws.ws_ypixel as f64 / ws.ws_row as f64) / (ws.ws_xpixel as f64 / ws.ws_col as f64))
}

/// The tmux commands the CLI and the view use.
pub mod tmux {
    use super::*;

    pub fn run(args: &[&str]) -> Option<Output> {
        Command::new("tmux").args(args).output().ok()
    }

    /// `tmux display -p FORMAT`, trimmed; None when empty or tmux is missing.
    pub fn format(f: &str) -> Option<String> {
        let out = run(&["display", "-p", f])?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    }

    /// `show-environment`'s lines: `NAME=value`, or `-NAME` for one removed.
    pub(super) fn parse_env(out: &str) -> Vec<(String, Option<String>)> {
        out.lines()
            .filter_map(|l| match l.strip_prefix('-') {
                Some(name) if !name.contains('=') => Some((name.to_string(), None)),
                _ => l.split_once('=').map(|(k, v)| (k.to_string(), Some(v.to_string()))),
            })
            .collect()
    }

    pub(super) fn visible_from(out: &str) -> bool {
        let mut it = out.split_whitespace();
        matches!((it.next(), it.next()), (Some("1"), Some(n)) if n != "0")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_and_passthrough() {
        let env = |k: &str| match k {
            "TMUX" => Some("/tmp/tmux-1000/default,1,0".to_string()),
            "TMUX_PANE" => Some("%4".to_string()),
            _ => None,
        };
        let h = Host::detect(&env);
        assert_eq!(h, Host::Tmux { pane: Some("%4".into()) });
        assert_eq!(h.passthrough("\x1b_Gx\x1b\\"), "\x1bPtmux;\x1b\x1b_Gx\x1b\x1b\\\x1b\\");
        let bare = Host::detect(&|_| None);
        assert_eq!(bare, Host::Bare);
        assert_eq!(bare.passthrough("\x1b_Gx\x1b\\"), "\x1b_Gx\x1b\\");
        assert!(bare.visible());
    }

    #[test]
    fn tmux_commands() {
        let h = Host::Tmux { pane: Some("%4".into()) };
        assert_eq!(h.last_pane_args().unwrap(), ["last-pane", "-t", "%4"]);
        let cmd = vec!["/nix/store/x/bin/agent-status".to_string(), "preview".into(), "/tmp/it's #1.png".into()];
        let a = h.popup_args(&cmd, "it's #1.png", true).unwrap();
        assert_eq!(&a[..4], ["last-pane", "-t", "%4", ";"]);
        assert_eq!(&a[4..12], ["display-popup", "-E", "-w", "90%", "-h", "90%", "-t", "%4"]);
        assert_eq!(&a[12..14], ["-T", " it's ##1.png "]);
        assert_eq!(a[14], "'/nix/store/x/bin/agent-status' 'preview' '/tmp/it'\\''s #1.png'");
        assert_eq!(a.len(), 15);
        assert_eq!(h.popup_args(&cmd, "t", false).unwrap()[0], "display-popup");
        let tmux = Host::Tmux { pane: Some("%9".into()) };
        assert_eq!(tmux.go_args("%4").unwrap(), ["switch-client", "-t", "%4"]);
        for odd in ["", "%", "4", "%4;kill-server", "-x"] {
            assert_eq!(tmux.go_args(odd), None, "{odd:?}");
        }
        assert_eq!(Host::Bare.go_args("%4"), None);
        assert_eq!(Host::window_args("@2", "ask"), ["set-option", "-w", "-t", "@2", "@agent_status", "ask"]);
        assert_eq!(Host::window_args("@2", ""), ["set-option", "-w", "-t", "@2", "-u", "@agent_status"]);
        assert_eq!((Host::Bare.window(), Host::Tmux { pane: None }.window()), (None, None));
        assert_eq!(h.copy_args("-x").unwrap(), ["set-buffer", "-w", "--", "-x"]);
        assert_eq!(Host::Bare.popup_args(&cmd, "t", true), None);
        assert_eq!(Host::Bare.copy_args("x"), None);
        assert_eq!(
            tmux::parse_env("DISPLAY=:0\n-SSH_CONNECTION\nWAYLAND_DISPLAY=wayland-1\n"),
            [("DISPLAY".to_string(), Some(":0".to_string())), ("SSH_CONNECTION".into(), None), ("WAYLAND_DISPLAY".into(), Some("wayland-1".into()))]
        );
    }

    #[test]
    fn visibility() {
        assert!(tmux::visible_from("1 1\n"));
        assert!(tmux::visible_from("1 2"));
        assert!(!tmux::visible_from("0 1"));
        assert!(!tmux::visible_from("1 0"));
    }
}
