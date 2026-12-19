//! Protocols (CON-223 of harness-multitool): one portable Markdown file a person who is not an
//! engineer hands to an agent, to get one concrete result done the right way. This crate reads and
//! checks one from its text, with no I/O, so the harness and the site use the same rules.
//!
//! `<name>/PROTOCOL.md` starts with YAML frontmatter between `---` lines (`protocol: 1`, `name`,
//! `title`, `description`, optional `author` and `version`), then plain sections, each a `## `
//! heading: Goal and Result (a checklist) are required; Ask first, Rules, Steps and Alternatives
//! (what to offer when the person does not like something) are not.

/// The format this harness reads.
pub const FORMAT: u32 = 1;
/// A protocol is a folder named after it holding this file (journal#2101), as a skill holds SKILL.md.
pub const FILE: &str = "PROTOCOL.md";
/// The largest protocol read: it goes whole into every turn's system prompt.
pub const MAX_BYTES: usize = 64 * 1024;

/// A protocol, read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Protocol {
    pub name: String,
    pub title: String,
    pub description: String,
    pub author: Option<String>,
    pub version: Option<String>,
    pub goal: String,
    pub ask_first: String,
    pub rules: String,
    pub steps: String,
    pub alternatives: String,
    /// The Result's items, each a thing the agent shows the person.
    pub result: Vec<String>,
    /// The whole file, as written.
    pub text: String,
}

/// A protocol's name: lowercase letters, digits and hyphens, 1 to 64.
pub fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 64 {
        return Err(format!("a protocol's name has 1 to 64 characters: {name:?}"));
    }
    if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || name.starts_with('-') {
        return Err(format!("a protocol's name has only lowercase letters, digits and hyphens: {name:?}"));
    }
    Ok(())
}

/// The frontmatter's fields and the body after it; none when the file has no frontmatter.
pub fn frontmatter(text: &str) -> Option<(Vec<(String, String)>, &str)> {
    let rest = text.trim_start_matches('\u{feff}').strip_prefix("---")?;
    let rest = rest.trim_start_matches('\r').strip_prefix('\n')?;
    let end = rest.find("\n---")?;
    let (front, after) = (&rest[..end], &rest[end + 4..]);
    let body = after.split_once('\n').map_or("", |(_, b)| b);
    let fields = front
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_string(), v.trim().trim_matches(|c| c == '"' || c == '\'').to_string()))
        })
        .collect();
    Some((fields, body))
}

/// Read and check a protocol's text. Refused, saying why, when it is not one.
pub fn parse(text: &str) -> Result<Protocol, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("a protocol is at most {} KB: this one is {} KB", MAX_BYTES / 1024, text.len().div_ceil(1024)));
    }
    let (fields, body) = frontmatter(text).ok_or("a protocol starts with its frontmatter between --- lines: protocol, name, title, description")?;
    let field = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let format = field("protocol").ok_or("the frontmatter has no `protocol:` (the format, 1)")?;
    match format.parse::<u32>() {
        Ok(n) if n >= 1 && n <= FORMAT => {}
        Ok(n) => return Err(format!("this protocol is of format {n}; this multitool reads format {FORMAT}")),
        Err(_) => return Err(format!("`protocol:` is the format's number, not {format:?}")),
    }
    let name = field("name").ok_or("the frontmatter has no `name:`")?;
    valid_name(&name)?;
    let title = field("title").ok_or("the frontmatter has no `title:`")?;
    let description = field("description").ok_or("the frontmatter has no `description:` (one line: what you get)")?;
    // The sections, by their `## ` headings.
    let mut sections: Vec<(String, String)> = Vec::new();
    for line in body.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            sections.push((heading.trim().to_lowercase(), String::new()));
        } else if let Some((_, text)) = sections.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    let section = |names: &[&str]| sections.iter().find(|(h, _)| names.contains(&h.as_str())).map(|(_, t)| t.trim().to_string()).unwrap_or_default();
    let goal = section(&["goal"]);
    if goal.is_empty() {
        return Err("a protocol has a `## Goal` section: the one result it is for".into());
    }
    let result_text = section(&["result"]);
    let result: Vec<String> = result_text
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let item = l.strip_prefix("- [ ]").or_else(|| l.strip_prefix("- [x]")).or_else(|| l.strip_prefix("- ")).or_else(|| l.strip_prefix("* ")).or_else(|| {
                let (n, rest) = l.split_once(". ")?;
                n.chars().all(|c| c.is_ascii_digit()).then_some(rest)
            })?;
            let item = item.trim();
            (!item.is_empty()).then(|| item.to_string())
        })
        .collect();
    if result.is_empty() {
        return Err("a protocol has a `## Result` section with its items as a list: what the agent shows the person at the end".into());
    }
    Ok(Protocol {
        name,
        title,
        description,
        author: field("author"),
        version: field("version"),
        goal,
        ask_first: section(&["ask first"]),
        rules: section(&["rules"]),
        steps: section(&["steps"]),
        alternatives: section(&["alternatives"]),
        result,
        text: text.to_string(),
    })
}

/// A protocol's file from its parts, as protocol_create writes it.
pub fn compose(name: &str, title: &str, description: &str, body: &str) -> String {
    let one = |s: &str| s.replace(['\n', '\r'], " ").trim().to_string();
    format!("---\nprotocol: {FORMAT}\nname: {name}\ntitle: {}\ndescription: {}\n---\n\n{}\n", one(title), one(description), body.trim())
}

/// A new protocol's skeleton, for `multitool protocol new`.
pub fn skeleton(name: &str) -> String {
    compose(
        name,
        "What the person gets, in a few words",
        "One line: the result, and what makes it done right.",
        "## Goal\nThe one result this protocol is for.\n\n## Ask first\n- What the agent asks the person before working, one thing at a time.\n\n## Rules\n- How the agent works: what it always does, what it never does, the level of quality.\n- Never ask for a secret key, a password or a seed phrase: the person enters them only in the provider's own page.\n\n## Steps\n1. The way to the result, when it has one.\n\n## Alternatives\n- If the person does not like X, offer Y.\n\n## Result\n- [ ] Each thing the agent shows the person at the end: a file, a link, a screenshot, a passed check.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const GOOD: &str = "---\nprotocol: 1\nname: one-page\ntitle: A page\ndescription: Your own page.\nauthor: someone\n---\n\n## Goal\nOne page.\n\n## Ask first\n- What it is for.\n\n## Rules\n- Plain HTML.\n\n## Alternatives\n- If not X, Y.\n\n## Result\n- [ ] A phone screenshot.\n- [ ] The files in a folder.\n3. How to publish it.\n";

    #[test]
    fn a_good_protocol_reads_with_its_sections_and_result() {
        let p = parse(GOOD).unwrap();
        assert_eq!((p.name.as_str(), p.title.as_str(), p.description.as_str(), p.author.as_deref()), ("one-page", "A page", "Your own page.", Some("someone")));
        assert_eq!(p.goal, "One page.");
        assert_eq!(p.ask_first, "- What it is for.");
        assert_eq!(p.rules, "- Plain HTML.");
        assert_eq!(p.alternatives, "- If not X, Y.");
        assert_eq!(p.steps, "");
        assert_eq!(p.result, vec!["A phone screenshot.", "The files in a folder.", "How to publish it."]);
    }

    #[test]
    fn what_is_not_a_protocol_is_refused_saying_why() {
        let no_front = "## Goal\nx\n## Result\n- y\n";
        assert!(parse(no_front).unwrap_err().contains("frontmatter"));
        assert!(parse(&GOOD.replace("name: one-page", "name: One Page")).unwrap_err().contains("lowercase"));
        assert!(parse(&GOOD.replace("protocol: 1", "protocol: 9")).unwrap_err().contains("format 9"));
        assert!(parse(&GOOD.replace("title: A page\n", "")).unwrap_err().contains("title"));
        assert!(parse(&GOOD.replace("## Goal\nOne page.", "")).unwrap_err().contains("Goal"));
        let no_result = &GOOD[..GOOD.find("## Result").unwrap()];
        assert!(parse(no_result).unwrap_err().contains("Result"));
        let big = format!("{GOOD}{}", "x".repeat(MAX_BYTES));
        assert!(parse(&big).unwrap_err().contains("64 KB"));
        // The skeleton `protocol new` writes is a protocol itself.
        assert!(parse(&skeleton("my-case")).is_ok());
    }

    /// Every public protocol of the repository (protocols/, journal#2095) is one: a bad one fails here.
    #[test]
    fn every_public_protocol_reads() {
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../protocols"));
        let mut n = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let folder = entry.path();
            let file = folder.file_name().unwrap().to_string_lossy().into_owned();
            if file == "index.json" {
                continue;
            }
            assert!(folder.is_dir() && folder.join(FILE).is_file(), "only protocols in protocols/, each a folder with {FILE}: {file}");
            let p = parse(&std::fs::read_to_string(folder.join(FILE)).unwrap()).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(p.name, file, "a folder is named after its protocol");
            assert!(!p.rules.is_empty() && !p.ask_first.is_empty(), "{file}: a public protocol has Ask first and Rules");
            n += 1;
        }
        assert!(n >= 1);
    }
}
