//! Redraw the squint images in a markdown file by running the commands beside them.
//!
//! A `<!-- squint -->` comment marks what runs. Above a bash block, it runs the block
//! as setup. Above an image, it draws the image with the bash block before it, or
//! with the command in `<!-- squint: COMMAND -->`. Marked blocks run in order in one
//! shell, in a scratch directory, with `squint` drawing SVG and `README_DIR` set to
//! the markdown file's directory.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

const SHELLS: [&str; 4] = ["bash", "sh", "shell", "zsh"];

/// One marked step: a script to run, and the image its output becomes, if any.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub line: usize,
    pub script: String,
    pub image: Option<PathBuf>,
}

/// What became of one image.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Unchanged,
    Updated,
    Stale,
}

struct Fence {
    marker: String,
    shell: bool,
    line: usize,
    body: String,
}

/// A `<!-- squint -->` mark, with the command of a `<!-- squint: COMMAND -->` mark.
#[derive(Debug, PartialEq, Eq)]
struct Mark(Option<String>);

fn marker(line: &str) -> Option<Mark> {
    let inner = line
        .trim()
        .strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim();
    let rest = inner.strip_prefix("squint")?;
    if rest.trim().is_empty() {
        return Some(Mark(None));
    }
    let command = rest.trim_start().strip_prefix(':')?.trim();
    Some(Mark((!command.is_empty()).then(|| command.to_string())))
}

fn fence_open(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    let c = trimmed.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = trimmed.chars().take_while(|x| *x == c).count();
    (run >= 3).then(|| (c.to_string().repeat(run), trimmed[run..].trim().to_string()))
}

fn closes(line: &str, marker: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= marker.len()
        && marker
            .chars()
            .next()
            .is_some_and(|c| trimmed.chars().all(|x| x == c))
}

/// The image path in an `<img src="...">` or `![alt](...)` line.
fn image_source(line: &str) -> Option<&str> {
    if let Some(start) = line.find("src=") {
        let rest = &line[start + 4..];
        let quote = rest.chars().next().filter(|q| *q == '"' || *q == '\'')?;
        let rest = &rest[1..];
        return rest.find(quote).map(|end| &rest[..end]);
    }
    let rest = &line[line.find("![")?..];
    let rest = &rest[rest.find("](")? + 2..];
    let end = rest.find([')', ' '])?;
    Some(&rest[..end])
}

/// The marked steps of `markdown`, in document order.
pub fn plan(markdown: &str) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    let mut last_shell: Option<String> = None;
    let mut pending: Option<(usize, Mark)> = None;
    let mut fence: Option<Fence> = None;
    let mut setup: Option<usize> = None;
    for (i, line) in markdown.lines().enumerate() {
        let number = i + 1;
        if let Some(open) = &mut fence {
            if closes(line, &open.marker) {
                let done = fence.take().expect("a fence is open");
                if done.shell {
                    if setup == Some(done.line) {
                        steps.push(Step {
                            line: done.line,
                            script: done.body.clone(),
                            image: None,
                        });
                        setup = None;
                    }
                    last_shell = Some(done.body);
                }
            } else {
                open.body.push_str(line);
                open.body.push('\n');
            }
            continue;
        }
        if let Some((marked, Mark(command))) = pending.take() {
            if line.trim().is_empty() {
                pending = Some((marked, Mark(command)));
                continue;
            }
            if let Some((_, info)) = fence_open(line) {
                let shell = info
                    .split_whitespace()
                    .next()
                    .is_some_and(|lang| SHELLS.contains(&lang));
                ensure!(
                    shell && command.is_none(),
                    "line {marked}: a squint mark above a code block needs a bash block and no command"
                );
                setup = Some(number);
            } else {
                let source = image_source(line).with_context(|| {
                    format!("line {marked}: a squint mark must sit above a bash block or an image")
                })?;
                ensure!(
                    Path::new(source).extension().is_some_and(|e| e == "svg"),
                    "line {number}: the image {source:?} is not an SVG"
                );
                ensure!(
                    !source.contains("://") && Path::new(source).is_relative(),
                    "line {number}: the image {source:?} is not a relative path"
                );
                let script = match command {
                    Some(command) => command,
                    None => last_shell.clone().with_context(|| {
                        format!("line {marked}: no bash block comes before this squint mark")
                    })?,
                };
                steps.push(Step {
                    line: marked,
                    script,
                    image: Some(PathBuf::from(source)),
                });
                continue;
            }
        }
        if let Some((marker, info)) = fence_open(line) {
            let shell = info
                .split_whitespace()
                .next()
                .is_some_and(|lang| SHELLS.contains(&lang));
            fence = Some(Fence {
                marker,
                shell,
                line: number,
                body: String::new(),
            });
        } else if let Some(command) = marker(line) {
            pending = Some((number, command));
        }
    }
    if let Some((marked, _)) = pending {
        bail!("line {marked}: a squint mark must sit above a bash block or an image");
    }
    Ok(steps)
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The bash script that runs every step, writing each image's SVG to `drawn/N.svg`.
fn script(
    steps: &[Step],
    name: &str,
    squint: &Path,
    width: usize,
    root: &Path,
    drawn: &Path,
) -> String {
    let mut out = String::from("set -e -o pipefail\n");
    let _ = writeln!(
        out,
        "squint() {{ {} --svg=markup --width {width} \"$@\"; }}\nexport -f squint\nexport README_DIR={}",
        quote(&squint.display().to_string()),
        quote(&root.display().to_string())
    );
    for (i, step) in steps.iter().enumerate() {
        let target = match step.image {
            Some(_) => quote(&drawn.join(format!("{i}.svg")).display().to_string()),
            None => "/dev/stderr".to_string(),
        };
        let _ = writeln!(
            out,
            "echo {} >&2\n{{\n{}\n}} > {target}",
            quote(&format!("squint readme: {name}:{}", step.line)),
            step.script.trim_end()
        );
    }
    out
}

/// Run the marked steps of the markdown file at `path` and redraw its images, or with
/// `check` only compare them; images are written only once every step succeeds.
pub fn redraw(path: &Path, width: usize, check: bool) -> Result<Vec<(PathBuf, Outcome)>> {
    let markdown =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let steps = plan(&markdown).with_context(|| format!("in {}", path.display()))?;
    ensure!(
        steps.iter().any(|s| s.image.is_some()),
        "{} has no squint-marked images",
        path.display()
    );
    let root = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let work = std::env::temp_dir().join(format!("squint-readme-{}", std::process::id()));
    fs::create_dir_all(&work)?;
    let result = (|| -> Result<Vec<(PathBuf, Outcome)>> {
        let drawn = work.join(".drawn");
        fs::create_dir_all(&drawn)?;
        let squint = std::env::current_exe().context("could not find the squint binary")?;
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let file = work.join(".squint-readme.sh");
        fs::write(&file, script(&steps, &name, &squint, width, &root, &drawn))?;
        let status = Command::new("bash")
            .arg(&file)
            .current_dir(&work)
            .stdin(Stdio::null())
            .status()
            .context("could not run bash")?;
        ensure!(
            status.success(),
            "a marked command failed, so no image was changed"
        );
        let mut outcomes = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let Some(image) = &step.image else { continue };
            let svg = fs::read(drawn.join(format!("{i}.svg")))?;
            ensure!(
                svg.starts_with(b"<svg"),
                "line {}: the command did not draw an SVG for {}",
                step.line,
                image.display()
            );
            let target = root.join(image);
            let outcome = match fs::read(&target) {
                Ok(old) if old == svg => Outcome::Unchanged,
                _ if check => Outcome::Stale,
                _ => {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&target, &svg)?;
                    Outcome::Updated
                }
            };
            outcomes.push((image.clone(), outcome));
        }
        Ok(outcomes)
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_run_setup_and_draw_images_from_the_block_above() {
        let markdown = "\
<!-- squint -->
```bash
X=1
```

Text.

```bash
squint a.bam
```

<!-- squint -->
<img src=\"img/a.svg\" width=\"100%\">

<!-- squint: squint \"$README_DIR/b.sam\" -->
![B](img/b.svg)
";
        let steps = plan(markdown).unwrap();
        assert_eq!(
            steps,
            vec![
                Step {
                    line: 2,
                    script: "X=1\n".into(),
                    image: None
                },
                Step {
                    line: 12,
                    script: "squint a.bam\n".into(),
                    image: Some("img/a.svg".into())
                },
                Step {
                    line: 15,
                    script: "squint \"$README_DIR/b.sam\"".into(),
                    image: Some("img/b.svg".into())
                },
            ]
        );
    }

    #[test]
    fn unmarked_blocks_and_images_are_left_alone() {
        let markdown = "```bash\nsquint in.bam\n```\n\n<img src=\"a.svg\">\n";
        assert_eq!(plan(markdown).unwrap(), vec![]);
    }

    #[test]
    fn a_mark_must_sit_above_a_block_or_an_image() {
        let error = plan("<!-- squint -->\nJust text.\n").unwrap_err();
        assert!(error.to_string().contains("line 1"));
        assert!(plan("```bash\nx\n```\n<!-- squint -->\n").is_err());
    }

    #[test]
    fn images_must_be_relative_svgs() {
        let block = "```bash\nsquint x\n```\n<!-- squint -->\n";
        assert!(plan(&format!("{block}<img src=\"/etc/x.svg\">\n")).is_err());
        assert!(plan(&format!("{block}<img src=\"https://x.io/a.svg\">\n")).is_err());
        assert!(plan(&format!("{block}<img src=\"a.png\">\n")).is_err());
    }

    #[test]
    fn a_mark_above_an_image_needs_a_block_before_it() {
        assert!(plan("<!-- squint -->\n<img src=\"a.svg\">\n").is_err());
    }

    #[test]
    fn markers_and_sources_are_parsed() {
        assert_eq!(marker("<!-- squint -->"), Some(Mark(None)));
        assert_eq!(
            marker("  <!--squint: squint x -->"),
            Some(Mark(Some("squint x".into())))
        );
        assert_eq!(marker("<!-- squinty -->"), None);
        assert_eq!(
            image_source(r#"<img src='a/b.svg' alt="x">"#),
            Some("a/b.svg")
        );
        assert_eq!(image_source("![x](a.svg \"title\")"), Some("a.svg"));
    }
}
