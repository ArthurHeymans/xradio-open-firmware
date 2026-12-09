//! Checks a built copy of the manual: broken internal links or anchors,
//! duplicate element IDs, pages without a title, empty navigation links and
//! unrendered Markdown or Liquid.
use anyhow::{Context, Result, ensure};
use html5gum::{DefaultEmitter, Token, Tokenizer};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

/// Kramdown and Liquid syntax that should never reach the HTML.
const ARTIFACTS: [&str; 4] = [r"\{:\s*[.#]", r"\{%", r"\]\(", r"\|---"];
/// The editing guide shows Liquid syntax on purpose.
const ARTIFACT_EXEMPT: &str = "contributing-docs.html";

/// The IDs, duplicate IDs and link targets of one page.
#[derive(Default)]
struct Page {
    ids: BTreeSet<String>,
    duplicates: Vec<String>,
    links: Vec<String>,
    text: String,
}

impl Page {
    fn parse(text: String) -> Self {
        let mut page = Page::default();
        let mut emitter = DefaultEmitter::default();
        // Keep `<` inside scripts and styles from opening tags.
        emitter.naively_switch_states(true);
        for token in Tokenizer::new_with_emitter(text.as_str(), emitter) {
            let Ok(Token::StartTag(tag)) = token else {
                continue;
            };
            let attribute = |name: &[u8]| {
                tag.attributes
                    .get(name)
                    .map(|value| String::from_utf8_lossy(&value.value).into_owned())
                    .filter(|value| !value.is_empty())
            };
            if let Some(id) = attribute(b"id")
                && !page.ids.insert(id.clone())
            {
                page.duplicates.push(id);
            }
            if matches!(&tag.name[..], b"a" | b"link" | b"img" | b"script") {
                page.links.extend(
                    [b"href".as_slice(), b"src"]
                        .into_iter()
                        .filter_map(attribute),
                );
            }
        }
        page.text = text;
        page
    }
}

fn load(dir: &Path, pages: &mut BTreeMap<PathBuf, Page>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            load(&path, pages)?;
        } else if path.extension().is_some_and(|ext| ext == "html") {
            pages.insert(path.clone(), Page::parse(fs::read_to_string(&path)?));
        }
    }
    Ok(())
}

/// `path` with `.` and `..` resolved lexically, as links are.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The file and fragment `link` on `page` points to.
fn target_of<'a>(root: &Path, page: &Path, link: &'a str, baseurl: &str) -> (PathBuf, &'a str) {
    let (link, fragment) = link.split_once('#').unwrap_or((link, ""));
    let mut path = link.split('?').next().unwrap_or_default();
    if !baseurl.is_empty()
        && let Some(rest) = path.strip_prefix(baseurl)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        path = if rest.is_empty() { "/" } else { rest };
    }
    let target = if let Some(absolute) = path.strip_prefix('/') {
        root.join(absolute)
    } else if !path.is_empty() {
        normalize(&page.parent().unwrap_or(root).join(path))
    } else {
        page.to_path_buf()
    };
    let target = if target.is_dir() {
        target.join("index.html")
    } else {
        target
    };
    (target, fragment)
}

fn problems(root: &Path, baseurl: &str) -> Result<Vec<String>> {
    // Links resolve lexically, so `..` must not reach above the root.
    let root = &root
        .canonicalize()
        .with_context(|| format!("reading {}", root.display()))?;
    let mut pages = BTreeMap::new();
    load(root, &mut pages)?;
    let artifacts = ARTIFACTS
        .iter()
        .map(|&pattern| Ok((pattern, Regex::new(pattern)?)))
        .collect::<Result<Vec<_>>>()?;
    let empty_title = Regex::new(r"<h1>\s*</h1>")?;
    let empty_link = Regex::new(r#"<a href="[^"]*"( aria-current="page")?>\s*</a>"#)?;
    let mut problems = Vec::new();
    for (path, page) in &pages {
        let name = path.strip_prefix(root)?.display();
        problems.extend(
            page.duplicates
                .iter()
                .map(|id| format!("duplicate id {id} in {name}")),
        );
        for link in &page.links {
            if ["http:", "https:", "data:", "mailto:"]
                .iter()
                .any(|scheme| link.starts_with(scheme))
            {
                continue;
            }
            let (target, fragment) = target_of(root, path, link, baseurl);
            if !target.exists() {
                problems.push(format!("broken link in {name}: {link}"));
            } else if !fragment.is_empty()
                && pages
                    .get(&target)
                    .is_some_and(|page| !page.ids.contains(fragment))
            {
                problems.push(format!("missing anchor in {name}: {link}"));
            }
        }
        if page.text.contains(r#"http-equiv="refresh""#) || page.text.contains("location.replace") {
            continue;
        }
        if empty_title.is_match(&page.text) {
            problems.push(format!("page without a title: {name}"));
        }
        if empty_link.is_match(&page.text) {
            problems.push(format!("empty navigation link in {name}"));
        }
        if path.file_name().is_some_and(|f| f != ARTIFACT_EXEMPT) {
            problems.extend(
                artifacts
                    .iter()
                    .filter(|(_, regex)| regex.is_match(&page.text))
                    .map(|(pattern, _)| format!("unrendered markup '{pattern}' in {name}")),
            );
        }
    }
    Ok(problems)
}

/// Check the site built into `root`. `baseurl` is the site's `baseurl`, such
/// as `/xradio-open-firmware`; links starting with it resolve from `root`.
pub fn check(root: &Path, baseurl: &str) -> Result<()> {
    let problems = problems(root, baseurl.trim_end_matches('/'))?;
    for problem in &problems {
        println!("{problem}");
    }
    println!("{} problems", problems.len());
    ensure!(problems.is_empty(), "the built manual has problems");
    Ok(())
}
