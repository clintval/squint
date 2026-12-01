//! Inline images in terminals that support them.
//!
//! `iTerm2`, `WezTerm` and the VS Code terminal take the `iTerm2` escape (OSC 1337);
//! Kitty and Ghostty take the Kitty graphics protocol. Inside tmux, escapes are
//! wrapped for passthrough, which tmux must allow (`set -g allow-passthrough on`).

use std::env;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::svg::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Iterm,
    Kitty,
}

/// The image protocol this terminal speaks, judged from the environment.
pub fn detect() -> Option<Protocol> {
    let var = |name: &str| env::var(name).unwrap_or_default();
    let (term, program) = (var("TERM"), var("TERM_PROGRAM"));
    if env::var_os("KITTY_WINDOW_ID").is_some()
        || term.contains("kitty")
        || term.contains("ghostty")
        || program.eq_ignore_ascii_case("ghostty")
    {
        return Some(Protocol::Kitty);
    }
    if matches!(program.as_str(), "iTerm.app" | "WezTerm" | "vscode")
        || var("LC_TERMINAL") == "iTerm2"
    {
        return Some(Protocol::Iterm);
    }
    None
}

/// Light or dark, from `COLORFGBG` when the terminal sets it, otherwise dark.
pub fn theme() -> Theme {
    let background = env::var("COLORFGBG")
        .ok()
        .and_then(|v| v.rsplit(';').next().and_then(|bg| bg.parse::<u8>().ok()));
    match background {
        Some(7 | 15) => Theme::Light,
        _ => Theme::Dark,
    }
}

/// Whether escapes must be wrapped for tmux passthrough.
pub fn in_tmux() -> bool {
    env::var_os("TMUX").is_some()
}

fn passthrough(escape: &str, tmux: bool) -> String {
    if tmux {
        format!("\x1bPtmux;{}\x1b\\", escape.replace('\x1b', "\x1b\x1b"))
    } else {
        escape.to_string()
    }
}

/// The escapes that show `png` inline, `columns` cells wide, followed by a newline.
pub fn escape(png: &[u8], columns: usize, protocol: Protocol, tmux: bool) -> String {
    let encoded = STANDARD.encode(png);
    let mut out = match protocol {
        Protocol::Iterm => passthrough(
            &format!(
                "\x1b]1337;File=inline=1;size={};width={columns};preserveAspectRatio=1:{encoded}\x07",
                png.len()
            ),
            tmux,
        ),
        Protocol::Kitty => {
            let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(4096).collect();
            let mut out = String::new();
            for (i, chunk) in chunks.iter().enumerate() {
                let more = u8::from(i + 1 < chunks.len());
                let head = if i == 0 {
                    format!("f=100,a=T,c={columns},m={more}")
                } else {
                    format!("m={more}")
                };
                out.push_str(&passthrough(
                    &format!("\x1b_G{head};{}\x1b\\", String::from_utf8_lossy(chunk)),
                    tmux,
                ));
            }
            out
        }
    };
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iterm_escapes_carry_size_and_width() {
        let out = escape(b"png", 100, Protocol::Iterm, false);
        assert!(out.starts_with("\x1b]1337;File=inline=1;size=3;width=100;"));
        assert!(out.ends_with("\x07\n"));
    }

    #[test]
    fn kitty_escapes_are_chunked() {
        let png = vec![0u8; 9000];
        let out = escape(&png, 80, Protocol::Kitty, false);
        assert_eq!(out.matches("\x1b_G").count(), 3);
        assert!(out.contains("f=100,a=T,c=80,m=1;"));
        assert!(out.contains("\x1b_Gm=0;"));
    }

    #[test]
    fn tmux_doubles_escape_characters() {
        let out = escape(b"png", 10, Protocol::Iterm, true);
        assert!(out.starts_with("\x1bPtmux;\x1b\x1b]1337;"));
    }
}
