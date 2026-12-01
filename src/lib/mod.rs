//! Draw SAM, BAM and CRAM templates in the terminal.

pub mod canvas;
pub mod card;
pub mod dictionary;
pub mod frame;
pub mod glyphs;
pub mod image;
pub mod input;
pub mod layout;
pub mod mods;
pub mod oneline;
pub mod record;
pub mod svg;
pub mod template;
pub mod values;
pub mod view;

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub use crate::svg::Theme;
use crate::template::{Template, Templates};
pub use crate::view::TagChoice;

/// Columns used when the output is not a terminal.
pub const DEFAULT_WIDTH: usize = 100;
/// Wider terminals are not filled, since drawings stop gaining detail and get harder to scan.
pub const MAX_WIDTH: usize = 120;
/// The narrowest drawing squint attempts.
pub const MIN_WIDTH: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum When {
    Auto,
    Always,
    Never,
}

pub struct Args {
    pub input: PathBuf,
    pub reference: Option<PathBuf>,
    pub oneline: bool,
    pub tags: TagChoice,
    pub width: Option<usize>,
    pub color: When,
    pub limit: Option<usize>,
    pub mods: Option<Vec<String>>,
    pub mod_threshold: f64,
    pub image: When,
    /// Write SVG here instead of drawing in the terminal; `-` for standard output.
    pub svg: Option<PathBuf>,
    pub theme: Option<Theme>,
}

/// Whether to write ANSI colors, honoring `NO_COLOR` in auto mode.
pub fn use_color(when: When) -> bool {
    match when {
        When::Always => true,
        When::Never => false,
        When::Auto => std::env::var_os("NO_COLOR").is_none() && io::stdout().is_terminal(),
    }
}

/// The drawing width: the flag, then the terminal, then [`DEFAULT_WIDTH`].
pub fn width(requested: Option<usize>) -> usize {
    requested
        .or_else(|| {
            terminal_size::terminal_size_of(io::stdout())
                .map(|(terminal_size::Width(w), _)| usize::from(w).min(MAX_WIDTH))
        })
        .unwrap_or(DEFAULT_WIDTH)
        .max(MIN_WIDTH)
}

pub fn run(args: &Args) -> Result<()> {
    let input = input::open(&args.input, args.reference.as_deref())?;
    let opts = view::Options {
        width: width(args.width),
        tags: args.tags.clone(),
        programs: input.header.programs.clone(),
        mods: args.mods.clone(),
        mod_threshold: args.mod_threshold,
        lanes: true,
    };
    if let Some(path) = &args.svg {
        let templates: Vec<Template> = Templates::new(input)
            .take(args.limit.unwrap_or(usize::MAX))
            .collect::<Result<_>>()?;
        let document = svg::document(&templates, &opts, args.theme.unwrap_or(Theme::Auto));
        if path == Path::new("-") {
            io::stdout().write_all(document.as_bytes())?;
        } else {
            std::fs::write(path, document)
                .with_context(|| format!("could not write {}", path.display()))?;
        }
        return Ok(());
    }
    let protocol = match args.image {
        When::Never => None,
        When::Auto if args.oneline || !io::stdout().is_terminal() => None,
        When::Auto => image::detect(),
        When::Always => image::detect().or(Some(image::Protocol::Iterm)),
    };
    let theme = args
        .theme
        .filter(|t| *t != Theme::Auto)
        .unwrap_or_else(image::theme);
    let text_opts = view::Options {
        lanes: protocol.is_none(),
        ..opts.clone()
    };
    let color = use_color(args.color);
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let result = (|| -> Result<()> {
        if args.oneline {
            out.write_all(oneline::header(opts.width).render(color).as_bytes())?;
        }
        if args.limit == Some(0) {
            return Ok(());
        }
        for (i, template) in Templates::new(input).enumerate() {
            let template = template?;
            if i > 0 && !args.oneline {
                out.write_all(b"\n")?;
            }
            let canvas = if args.oneline {
                oneline::line(&template, opts.width)
            } else if let (Some(protocol), false) = (protocol, template.is_unmapped()) {
                let drawing = svg::untitled(&template, &opts, theme);
                let png = svg::png(&drawing, 2.0)?;
                out.write_all(view::title(&template, opts.width).render(color).as_bytes())?;
                out.write_all(
                    image::escape(&png, opts.width, protocol, image::in_tmux()).as_bytes(),
                )?;
                view::template(&template, &text_opts)
            } else {
                view::template(&template, &opts)
            };
            out.write_all(canvas.render(color).as_bytes())?;
            if args.limit.is_some_and(|limit| i + 1 >= limit) {
                break;
            }
        }
        out.flush()?;
        Ok(())
    })();
    match result {
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            Ok(())
        }
        other => other.context("could not draw the input"),
    }
}
