//! What a folder says about itself, read on demand and never stored: the git branch
//! checked out in it, and the favicon a Project's folder ships. Only files are read;
//! no git process runs and nothing in the folder changes.
use std::path::{Component, Path, PathBuf};

/// The branch of the repository a folder is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    Named(String),
    /// A checked-out commit, shortened as git shortens it.
    Detached(String),
    /// The folder is in a repository whose HEAD could not be read.
    Unreadable,
}

/// The git directory of the repository `folder` is in: `.git` itself, or the one a
/// `.git` file names (a linked worktree or submodule).
fn git_dir(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find_map(|dir| {
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let named = text.trim().strip_prefix("gitdir:")?.trim();
        Some(dir.join(named))
    })
}

/// `None` when the folder is not in a git repository.
pub fn branch(folder: &Path) -> Option<Branch> {
    let head = git_dir(folder)?.join("HEAD");
    let Ok(text) = std::fs::read_to_string(head) else {
        return Some(Branch::Unreadable);
    };
    let text = text.trim();
    if let Some(reference) = text.strip_prefix("ref:") {
        let reference = reference.trim();
        let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
        return Some(if name.is_empty() {
            Branch::Unreadable
        } else {
            Branch::Named(name.to_owned())
        });
    }
    let commit = text.len() >= 40 && text.chars().all(|c| c.is_ascii_hexdigit());
    Some(match text.get(..7) {
        Some(short) if commit => Branch::Detached(short.to_owned()),
        _ => Branch::Unreadable,
    })
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// A favicon's bytes and media type, for the Project icon.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Favicon {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Where web projects keep their favicon, in the order looked at.
const ICON_FOLDERS: [&str; 5] = ["", "public", "static", "app", "src"];
const ICON_NAMES: [&str; 5] = [
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "icon.svg",
    "icon.png",
];
/// A favicon is small; anything larger is not one.
const MAX_ICON_BYTES: u64 = 512 * 1024;

fn mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    })
}

/// The icon at `path` when it resolves, through any links, to a file inside `root`
/// (the folder, already canonical): a link out of the folder is never followed.
fn read_icon(root: &Path, path: &Path) -> Option<Favicon> {
    let mime = mime(path)?;
    let path = path.canonicalize().ok()?;
    if !path.starts_with(root) {
        return None;
    }
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_ICON_BYTES {
        return None;
    }
    Some(Favicon {
        mime,
        bytes: std::fs::read(&path).ok()?,
    })
}

fn find_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn attribute_value<'a>(tag: &'a str, needle: &[u8]) -> Option<&'a str> {
    let at = find_ascii_ignore_case(tag.as_bytes(), needle)? + needle.len();
    let rest = tag.get(at..)?;
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        rest.get(1..)?.split(quote).next()
    } else {
        rest.split(|c: char| c.is_whitespace() || c == '>').next()
    }
}

/// The `href` of each `<link rel="… icon …">` in an HTML page, in order. A rough scan,
/// not a parser: a page that hides its icon from it just gets the letter tile.
fn icon_links(html: &str) -> Vec<String> {
    let head_end = find_ascii_ignore_case(html.as_bytes(), b"</head>").unwrap_or(html.len());
    let head = &html[..head_end];
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = head
        .get(from..)
        .and_then(|rest| find_ascii_ignore_case(rest.as_bytes(), b"<link"))
    {
        let start = from + offset;
        let end = head
            .get(start..)
            .and_then(|rest| rest.find('>'))
            .map_or(head.len(), |end| start + end);
        let Some(tag) = head.get(start..end) else {
            break;
        };
        if let Some(rel) = attribute_value(tag, b"rel=")
            && rel
                .split_whitespace()
                .any(|word| word.eq_ignore_ascii_case("icon"))
            && let Some(href) = attribute_value(tag, b"href=")
        {
            found.push(href.to_owned());
        }
        from = end;
    }
    found
}

/// The relative path an icon link names, or `None` for one that names another site,
/// inline data, or a place above the page as written. Where it leads once links are
/// followed is checked when the icon is read.
fn link_target(href: &str) -> Option<PathBuf> {
    if href.contains("://") || href.starts_with("data:") || href.starts_with("//") {
        return None;
    }
    let path = href.split(['?', '#']).next()?.trim_start_matches('/');
    let relative = PathBuf::from(path);
    relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then_some(relative)
}

/// The favicon a Project's folder ships, looked for where web projects keep one,
/// then as the icon an `index.html` links to.
pub fn favicon(folder: &Path) -> Option<Favicon> {
    let root = folder.canonicalize().ok()?;
    if !root.is_dir() {
        return None;
    }
    let mut existing_dirs: Vec<(&str, PathBuf)> = Vec::with_capacity(ICON_FOLDERS.len());
    let mut public_dir: Option<PathBuf> = None;
    for dir in ICON_FOLDERS {
        let path = if dir.is_empty() {
            folder.to_path_buf()
        } else {
            let candidate = folder.join(dir);
            if !candidate.is_dir() {
                continue;
            }
            if dir == "public" {
                public_dir = Some(candidate.clone());
            }
            candidate
        };
        existing_dirs.push((dir, path));
    }
    for (_, dir_path) in &existing_dirs {
        for name in ICON_NAMES {
            if let Some(icon) = read_icon(&root, &dir_path.join(name)) {
                return Some(icon);
            }
        }
    }
    for (dir, dir_path) in &existing_dirs {
        let page = dir_path.join("index.html");
        let Ok(html) = std::fs::read_to_string(&page) else {
            continue;
        };
        for href in icon_links(&html) {
            let Some(relative) = link_target(&href) else {
                continue;
            };
            // "/favicon.svg" is served from the web root, which is the page's folder
            // or a public folder beside it.
            if let Some(icon) = read_icon(&root, &dir_path.join(&relative)) {
                return Some(icon);
            }
            if *dir != "public"
                && let Some(public) = &public_dir
                && let Some(icon) = read_icon(&root, &public.join(&relative))
            {
                return Some(icon);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn branch_reads_head_without_running_git() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("web-app");
        let nested = repo.join("src/limiter");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(branch(&repo), None, "not a repository yet");

        write(
            &repo.join(".git/HEAD"),
            "ref: refs/heads/rate-limit-logins\n",
        );
        assert_eq!(
            branch(&nested),
            Some(Branch::Named("rate-limit-logins".into()))
        );

        write(
            &repo.join(".git/HEAD"),
            "3f9c2a1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\n",
        );
        assert_eq!(branch(&repo), Some(Branch::Detached("3f9c2a1".into())));

        write(&repo.join(".git/HEAD"), "garbage");
        assert_eq!(branch(&repo), Some(Branch::Unreadable));
    }

    #[test]
    fn branch_follows_a_linked_worktree() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("wt");
        write(
            &worktree.join(".git"),
            "gitdir: ../main/.git/worktrees/wt\n",
        );
        write(
            &root.path().join("main/.git/worktrees/wt/HEAD"),
            "ref: refs/heads/feature/x",
        );
        assert_eq!(branch(&worktree), Some(Branch::Named("feature/x".into())));
    }

    #[test]
    fn favicon_is_found_where_web_projects_keep_it() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(favicon(root.path()), None);
        write(&root.path().join("public/favicon.png"), "png");
        write(&root.path().join("src/favicon.svg"), "<svg/>");
        // public/ comes before src/.
        assert_eq!(
            favicon(root.path()),
            Some(Favicon {
                mime: "image/png",
                bytes: b"png".to_vec()
            })
        );
    }

    #[test]
    fn favicon_follows_index_html_but_never_leaves_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("secret.svg");
        write(&outside, "<svg/>");
        let project = root.path().join("site");
        write(
            &project.join("index.html"),
            r#"<head><link rel="stylesheet" href="a.css"><link rel="icon" href="../secret.svg"><link href="/brand/mark.svg?v=2" rel="shortcut icon"></head>"#,
        );
        assert_eq!(favicon(&project), None, "mark.svg is not there yet");
        write(&project.join("public/brand/mark.svg"), "<svg>mark</svg>");
        assert_eq!(
            favicon(&project).map(|icon| (icon.mime, icon.bytes)),
            Some(("image/svg+xml", b"<svg>mark</svg>".to_vec()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_favicon_linked_from_outside_the_folder_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("secret.svg");
        write(&outside, "<svg>secret</svg>");
        let project = root.path().join("site");
        std::fs::create_dir_all(project.join("public")).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("public/favicon.svg")).unwrap();
        assert_eq!(favicon(&project), None);

        // A link that stays inside the folder still counts.
        write(&project.join("brand/mark.svg"), "<svg>mark</svg>");
        std::fs::remove_file(project.join("public/favicon.svg")).unwrap();
        std::os::unix::fs::symlink(
            project.join("brand/mark.svg"),
            project.join("public/favicon.svg"),
        )
        .unwrap();
        assert_eq!(
            favicon(&project).map(|icon| icon.bytes),
            Some(b"<svg>mark</svg>".to_vec())
        );
    }
}
