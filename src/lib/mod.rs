//! Draw SAM, BAM and CRAM templates in the terminal.

pub mod bases;
pub mod canvas;
pub mod card;
pub mod checks;
pub mod dictionary;
pub mod family;
pub mod frame;
pub mod glyphs;
pub mod igv;
pub mod input;
pub mod layout;
pub mod mods;
pub mod oneline;
pub mod record;
pub mod region;
pub mod template;
pub mod values;
pub mod view;

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};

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
    pub links: When,
    pub bases: bool,
    pub at: Option<(String, u64)>,
    /// Regions to query on an indexed BAM or CRAM, completing each template from the index.
    pub regions: Vec<String>,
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
    let (header, templates): (input::Header, Box<dyn Iterator<Item = Result<Template>>>) =
        if args.regions.is_empty() {
            let input = input::open(&args.input, args.reference.as_deref())?;
            (input.header.clone(), Box::new(Templates::new(input)))
        } else {
            let (mut fetcher, header) =
                region::Fetcher::open(&args.input, args.reference.as_deref())?;
            let templates = region::templates(&mut fetcher, &args.regions, args.limit)?;
            (header, Box::new(templates.into_iter().map(Ok)))
        };
    let opts = view::Options {
        width: width(args.width),
        tags: args.tags.clone(),
        programs: header.programs.clone(),
        mods: args.mods.clone(),
        mod_threshold: args.mod_threshold,
        lengths: header.lengths.clone(),
        bases: args.bases,
        at: args.at.clone(),
        igv: match args.links {
            When::Never => None,
            When::Auto if !io::stdout().is_terminal() => None,
            _ => Some(igv::Igv {
                file: igv::source(&args.input, &header.programs_lines),
            }),
        },
    };
    let color = use_color(args.color);
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let (templates, families) = family::detect(templates, header.template_coordinate);
    let result = (|| -> Result<()> {
        if args.oneline {
            let header = if families {
                family::header(opts.width)
            } else {
                oneline::header(opts.width)
            };
            out.write_all(header.render(color).as_bytes())?;
        }
        if args.limit == Some(0) {
            return Ok(());
        }
        let items: Box<dyn Iterator<Item = Result<family::Item>>> = if families {
            Box::new(family::Families::new(templates))
        } else {
            Box::new(templates.map(|t| t.map(family::Item::Template)))
        };
        for (i, item) in items.enumerate() {
            let item = item?;
            if i > 0 && !args.oneline {
                out.write_all(b"\n")?;
            }
            let canvas = match &item {
                family::Item::Template(t) if args.oneline => oneline::line(t, &opts),
                family::Item::Template(t) => view::template(t, &opts),
                family::Item::Family { id, members } if args.oneline => {
                    family::line(id, members, &opts)
                }
                family::Item::Family { id, members } => family::draw(id, members, &opts),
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
