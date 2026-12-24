/// Summary of a rule-based polish pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteResult {
    pub text: String,
    pub changes: usize,
}

const OPENERS_TO_DROP: &[&str] = &[
    "it is important to note that ",
    "it's important to note that ",
    "it is worth noting that ",
    "it's worth noting that ",
    "it should be noted that ",
    "it is worth mentioning that ",
    "in today's fast-paced world, ",
    "in today's digital age, ",
    "in today's modern world, ",
    "needless to say, ",
    "at the end of the day, ",
];

const PHRASE_REPLACEMENTS: &[(&str, &str)] = &[
    ("due to the fact that", "because"),
    ("in order to", "to"),
    ("for the purpose of", "for"),
    ("with the aim of", "to"),
    ("in the event that", "if"),
    ("at this point in time", "now"),
    ("a wide range of", "many"),
    ("a wide variety of", "many"),
    ("plays a crucial role in", "is key to"),
    ("plays a pivotal role in", "is central to"),
    ("plays an important role in", "matters for"),
    ("unlock the potential of", "get more from"),
    ("embark on a journey", "start"),
    ("delving into", "looking into"),
    ("delves into", "looks into"),
    ("delve into", "look into"),
    ("tapestry of", "mix of"),
    ("testament to", "sign of"),
    ("utilization", "use"),
    ("utilizing", "using"),
    ("utilizes", "uses"),
    ("utilize", "use"),
    ("leveraging", "using"),
    ("leverages", "uses"),
    ("leverage", "use"),
    ("facilitating", "helping"),
    ("facilitates", "helps"),
    ("facilitate", "help"),
    ("commence", "start"),
    ("ascertain", "find out"),
    ("subsequently", "then"),
    ("nevertheless", "still"),
    ("nonetheless", "still"),
    ("consequently", "so"),
    ("comprehensive", "full"),
    ("groundbreaking", "new"),
    ("seamlessly", "smoothly"),
    ("seamless", "smooth"),
    ("multifaceted", "layered"),
    ("robust", "solid"),
];

const CONTRACTIONS: &[(&str, &str)] = &[
    ("cannot", "can't"),
    ("can not", "can't"),
    ("do not", "don't"),
    ("does not", "doesn't"),
    ("did not", "didn't"),
    ("is not", "isn't"),
    ("are not", "aren't"),
    ("was not", "wasn't"),
    ("were not", "weren't"),
    ("will not", "won't"),
    ("would not", "wouldn't"),
    ("should not", "shouldn't"),
    ("could not", "couldn't"),
    ("have not", "haven't"),
    ("has not", "hasn't"),
    ("had not", "hadn't"),
    ("they are", "they're"),
    ("we are", "we're"),
    ("you are", "you're"),
    ("they have", "they've"),
    ("we have", "we've"),
    ("i am", "I'm"),
    ("i have", "I've"),
    ("i will", "I'll"),
];

const FOLLOWING_WORD_CONTRACTIONS: &[(&str, &str)] = &[
    ("it is", "it's"),
    ("that is", "that's"),
    ("there is", "there's"),
];

/// Rewrites stiff AI-style prose using offline rules while keeping Markdown structure intact.
pub fn polish_text(input: &str) -> RewriteResult {
    let line_ending = if input.contains("\r\n") { "\r\n" } else { "\n" };
    let ends_with_newline = input.ends_with('\n');
    let mut out_lines = Vec::new();
    let mut changes = 0usize;
    let mut in_fence = false;
    let mut fence_marker = "";
    let mut in_frontmatter = false;
    let mut transition_seen = 0usize;

    for (idx, raw_line) in input.lines().enumerate() {
        let trimmed = raw_line.trim_start();
        if idx == 0 && raw_line.trim() == "---" {
            in_frontmatter = true;
            out_lines.push(raw_line.to_owned());
            continue;
        }
        if in_frontmatter {
            if raw_line.trim() == "---" {
                in_frontmatter = false;
            }
            out_lines.push(raw_line.to_owned());
            continue;
        }

        if let Some(marker) = fence_prefix(trimmed) {
            if !in_fence {
                in_fence = true;
                fence_marker = marker;
            } else if marker == fence_marker {
                in_fence = false;
            }
            out_lines.push(raw_line.to_owned());
            continue;
        }
        if in_fence || trimmed.is_empty() {
            if trimmed.is_empty() {
                transition_seen = 0;
            }
            out_lines.push(raw_line.to_owned());
            continue;
        }

        let (prefix, body) = split_markdown_prefix(raw_line);
        let rewritten = rewrite_line_with_protected_spans(body, &mut changes, &mut transition_seen);
        out_lines.push(format!("{prefix}{rewritten}"));
    }

    let mut joined = out_lines.join(line_ending);
    if ends_with_newline {
        joined.push_str(line_ending);
    }
    RewriteResult {
        text: joined,
        changes,
    }
}

fn fence_prefix(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn split_markdown_prefix(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    let rest = &line[i..];
    if rest.starts_with('#') {
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        if rest.as_bytes().get(hashes) == Some(&b' ') {
            return line.split_at(i + hashes + 1);
        }
    }
    if rest.starts_with("> ") {
        return line.split_at(i + 2);
    }
    for bullet in ["- ", "* ", "+ "] {
        if rest.starts_with(bullet) {
            return line.split_at(i + 2);
        }
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let after = &rest.as_bytes()[digits..];
        if after.starts_with(b". ") || after.starts_with(b"- ") {
            return line.split_at(i + digits + 2);
        }
    }
    line.split_at(i)
}

fn rewrite_line_with_protected_spans(
    line: &str,
    changes: &mut usize,
    transition_seen: &mut usize,
) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;

    while !rest.is_empty() {
        if let Some((prolog, protected, tail)) = next_protected_span(rest) {
            if !prolog.is_empty() {
                out.push_str(&rewrite_prose(prolog, changes, transition_seen));
            }
            out.push_str(protected);
            rest = tail;
        } else {
            out.push_str(&rewrite_prose(rest, changes, transition_seen));
            break;
        }
    }
    out
}

/// Finds the earliest inline code span, markdown link target, or URL so prose rules skip it.
fn next_protected_span(s: &str) -> Option<(&str, &str, &str)> {
    let mut best: Option<(usize, usize)> = None;

    if let Some(start) = s.find('`') {
        if let Some(rel_end) = s[start + 1..].find('`') {
            best = Some((start, start + 1 + rel_end + 1));
        }
    }
    if let Some(link_start) = s.find("](") {
        if let Some(rel_end) = s[link_start + 2..].find(')') {
            let candidate = (link_start, link_start + 2 + rel_end + 1);
            if best.is_none_or(|b| candidate.0 < b.0) {
                best = Some(candidate);
            }
        }
    }
    for scheme in ["https://", "http://"] {
        if let Some(url_start) = s.find(scheme) {
            let end_offset = s[url_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(s.len() - url_start);
            let candidate = (url_start, url_start + end_offset);
            if best.is_none_or(|b| candidate.0 < b.0) {
                best = Some(candidate);
            }
        }
    }

    best.map(|(start, end)| (&s[..start], &s[start..end], &s[end..]))
}

fn rewrite_prose(prose: &str, changes: &mut usize, transition_seen: &mut usize) -> String {
    let mut text = prose.to_owned();

    // Remove em dashes so sentences do not lean on a common AI punctuation tell.
    for dash in [" — ", "—", " – "] {
        if text.contains(dash) {
            text = text.replace(dash, ", ");
            *changes += 1;
        }
    }

    text = strip_sentence_openers(&text, changes, transition_seen);

    for &(from, to) in PHRASE_REPLACEMENTS {
        text = replace_word_phrase(&text, from, to, changes);
    }
    for &(from, to) in CONTRACTIONS {
        text = replace_word_phrase(&text, from, to, changes);
    }
    for &(from, to) in FOLLOWING_WORD_CONTRACTIONS {
        text = replace_before_word(&text, from, to, changes);
    }

    text = split_long_compounds(&text, changes);
    cleanup_spacing(&text)
}

fn strip_sentence_openers(
    input: &str,
    changes: &mut usize,
    transition_seen: &mut usize,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;
    let mut at_sentence_start = true;

    while idx < input.len() {
        if at_sentence_start {
            // Preserve leading spaces between sentences without altering them.
            let ws_len = input[idx..]
                .chars()
                .take_while(|c| *c == ' ')
                .map(char::len_utf8)
                .sum::<usize>();
            out.push_str(&input[idx..idx + ws_len]);
            idx += ws_len;
            if idx >= input.len() {
                break;
            }

            let slice = &input[idx..];
            let lower = slice.to_ascii_lowercase();
            let mut matched = false;

            for &opener in OPENERS_TO_DROP {
                if lower.starts_with(opener) {
                    idx += opener.len();
                    if let Some(next_ch) = input[idx..].chars().next() {
                        out.extend(next_ch.to_uppercase());
                        idx += next_ch.len_utf8();
                    }
                    *changes += 1;
                    matched = true;
                    break;
                }
            }

            if !matched {
                for &(from, repl) in &[
                    ("furthermore, ", "Also, "),
                    ("moreover, ", "Plus, "),
                    ("additionally, ", ""),
                    ("in conclusion, ", "Overall, "),
                    ("to summarize, ", "In short, "),
                    ("in summary, ", "In short, "),
                    ("to conclude, ", "Overall, "),
                ] {
                    if lower.starts_with(from) {
                        idx += from.len();
                        let actual_repl = if matches!(
                            from,
                            "furthermore, " | "moreover, " | "additionally, "
                        ) {
                            *transition_seen += 1;
                            if *transition_seen > 1 || repl.is_empty() {
                                ""
                            } else {
                                repl
                            }
                        } else {
                            repl
                        };
                        if actual_repl.is_empty() {
                            if let Some(next_ch) = input[idx..].chars().next() {
                                out.extend(next_ch.to_uppercase());
                                idx += next_ch.len_utf8();
                            }
                        } else {
                            out.push_str(actual_repl);
                        }
                        *changes += 1;
                        matched = true;
                        break;
                    }
                }
            }

            at_sentence_start = false;
            if matched {
                continue;
            }
        }

        let ch = input[idx..].chars().next().unwrap();
        out.push(ch);
        idx += ch.len_utf8();
        if matches!(ch, '.' | '!' | '?')
            && input[idx..].chars().next().is_some_and(|c| c == ' ')
        {
            at_sentence_start = true;
        }
    }

    out
}

fn replace_word_phrase(input: &str, from: &str, to: &str, changes: &mut usize) -> String {
    replace_matching(input, from, to, false, changes)
}

fn replace_before_word(input: &str, from: &str, to: &str, changes: &mut usize) -> String {
    replace_matching(input, from, to, true, changes)
}

fn replace_matching(
    input: &str,
    from: &str,
    to: &str,
    require_following_word: bool,
    changes: &mut usize,
) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains(from) {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while let Some(rel) = lower[pos..].find(from) {
        let start = pos + rel;
        let end = start + from.len();

        let left_ok = input[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '\'');
        let right_ok = input[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '\'');
        let follow_ok = !require_following_word
            || is_followed_by_word(&input[end..]);

        if left_ok && right_ok && follow_ok {
            out.push_str(&input[pos..start]);
            let original = &input[start..end];
            out.push_str(&match_case(original, to));
            *changes += 1;
            pos = end;
        } else {
            let ch = input[start..].chars().next().unwrap();
            let next_pos = start + ch.len_utf8();
            out.push_str(&input[pos..next_pos]);
            pos = next_pos;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn is_followed_by_word(tail: &str) -> bool {
    let mut chars = tail.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first != ' ' {
        return false;
    }
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
}

fn match_case(original: &str, replacement: &str) -> String {
    // Preserve intentional uppercase pronouns like "I'm".
    if replacement.starts_with("I'") {
        return replacement.to_owned();
    }
    let first_upper = original.chars().next().is_some_and(char::is_uppercase);
    if !first_upper {
        return replacement.to_owned();
    }
    let mut chars = replacement.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Breaks long compound sentences joined by ", and " or "; " to vary sentence length.
fn split_long_compounds(input: &str, changes: &mut usize) -> String {
    let mut out = String::with_capacity(input.len());
    let mut start = 0usize;

    for (idx, ch) in input.char_indices() {
        if matches!(ch, '.' | '!' | '?') {
            let next = idx + ch.len_utf8();
            if next == input.len() || input[next..].starts_with(' ') {
                let sentence = &input[start..next];
                out.push_str(&maybe_split_sentence(sentence, changes));
                start = next;
            }
        }
    }
    if start < input.len() {
        out.push_str(&maybe_split_sentence(&input[start..], changes));
    }
    out
}

fn maybe_split_sentence(sentence: &str, changes: &mut usize) -> String {
    if sentence.split_whitespace().count() < 26 {
        return sentence.to_owned();
    }
    for delim in [", and ", "; "] {
        for (idx, _) in sentence.match_indices(delim) {
            let left = &sentence[..idx];
            let right = &sentence[idx + delim.len()..];
            if left.split_whitespace().count() >= 9 && right.split_whitespace().count() >= 9 {
                let mut rebuilt = String::with_capacity(sentence.len());
                rebuilt.push_str(left);
                rebuilt.push_str(". ");
                let mut chars = right.chars();
                if let Some(first) = chars.next() {
                    rebuilt.extend(first.to_uppercase());
                    rebuilt.push_str(chars.as_str());
                }
                *changes += 1;
                return rebuilt;
            }
        }
    }
    sentence.to_owned()
}

fn cleanup_spacing(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = false;
    for ch in input.chars() {
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            if matches!(ch, ',' | '.' | '!' | '?') && out.ends_with(' ') {
                out.pop();
            }
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_fillers_and_adds_contractions() {
        let input = "It is important to note that we cannot utilize this tool in order to fix everything. Furthermore, it is clear that they are not ready, and we are fine.";
        let res = polish_text(input);
        assert!(res.changes > 0);
        assert!(!res.text.contains("It is important to note that"));
        assert!(!res.text.contains("utilize"));
        assert!(!res.text.contains("in order to"));
        assert!(res.text.contains("can't"));
        assert!(res.text.contains("use"));
        assert!(res.text.contains("it's"));
        assert!(res.text.contains("aren't"));
        assert!(res.text.contains("we're"));
    }

    #[test]
    fn preserves_markdown_code_blocks_inline_code_and_urls() {
        let input = "# Title\n\nUse `cannot_utilize` and visit https://example.com/in-order-to for details.\n\n```rust\nlet x = \"cannot utilize\";\n```\n";
        let res = polish_text(input);
        assert!(res.text.contains("`cannot_utilize`"));
        assert!(res.text.contains("https://example.com/in-order-to"));
        assert!(res.text.contains("let x = \"cannot utilize\";"));
        assert!(res.text.starts_with("# Title\n"));
    }

    #[test]
    fn does_not_contract_trailing_it_is() {
        let input = "That is just how it is.";
        let res = polish_text(input);
        assert!(res.text.ends_with("it is."));
    }

    #[test]
    fn splits_long_compound_sentences() {
        let input = "The local analyzer reads every paragraph carefully to measure variation across the whole document, and it also checks whether the author repeats identical sentence openings throughout every single section.";
        let res = polish_text(input);
        assert!(res.text.contains(". It also checks"));
    }
}
