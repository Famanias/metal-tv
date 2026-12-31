//! What a tag is. Albums are tags too, and capitals never matter in them.

pub const MAX_TAG_CHARS: usize = 32;

pub fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `text` as a tag: without a leading `#`, on one line, and not too long.
pub fn tidy_tag(text: &str) -> String {
    let words: Vec<&str> = text.trim().trim_start_matches('#').split_whitespace().collect();
    words.join(" ").chars().take(MAX_TAG_CHARS).collect()
}

/// Adds `text` as a tag, never twice in another case.
pub fn add_tag(tags: &mut Vec<String>, text: &str) {
    let tag = tidy_tag(text);
    let known = tags.iter().any(|t| same_tag(t, &tag));
    if !tag.is_empty() && !known {
        tags.push(tag);
    }
}
