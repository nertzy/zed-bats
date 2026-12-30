use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(relative)
}

fn read_toml(relative: &str) -> toml::Table {
    let path = repo_path(relative);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    text.parse()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn read_snippets_json(path: &Path) -> serde_json::Map<String, serde_json::Value> {
    let text =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    value
        .as_object()
        .unwrap_or_else(|| panic!("{}: expected a top-level JSON object", path.display()))
        .clone()
}

fn prefixes_for<'a>(name: &str, value: &'a serde_json::Value) -> Vec<&'a str> {
    match value {
        serde_json::Value::String(prefix) => vec![prefix.as_str()],
        serde_json::Value::Array(prefixes) => {
            assert!(
                !prefixes.is_empty(),
                "snippet {name:?} has an empty prefix array"
            );
            prefixes
                .iter()
                .map(|prefix| {
                    prefix
                        .as_str()
                        .unwrap_or_else(|| panic!("snippet {name:?} has a non-string prefix"))
                })
                .collect()
        }
        other => panic!("snippet {name:?} prefix must be string or array, got {other}"),
    }
}

fn body_to_string(name: &str, body: &serde_json::Value) -> String {
    match body {
        serde_json::Value::String(line) => line.clone(),
        serde_json::Value::Array(lines) => {
            assert!(
                !lines.is_empty(),
                "snippet {name:?} has an empty body array"
            );
            lines
                .iter()
                .map(|line| {
                    line.as_str()
                        .unwrap_or_else(|| panic!("snippet {name:?} has a non-string body line"))
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        other => panic!("snippet {name:?} body must be string or array, got {other}"),
    }
}

/// Expands a Zed/LSP snippet body into plain text using each placeholder's default value,
/// failing on unescaped `$` outside tabstops or malformed `${...}` placeholders.
fn expand_snippet(name: &str, source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let rest = expand_snippet_inner(name, source, false, &mut output);
    assert!(
        rest.is_empty(),
        "snippet {name:?} left unparsed trailing text: {rest:?}"
    );
    output
}

fn expand_snippet_inner<'a>(
    name: &str,
    mut source: &'a str,
    nested: bool,
    output: &mut String,
) -> &'a str {
    while let Some(ch) = source.chars().next() {
        match ch {
            '\\' => {
                source = &source[1..];
                if let Some(escaped) = source.chars().next() {
                    if matches!(escaped, '$' | '\\' | '}') {
                        output.push(escaped);
                        source = &source[1..];
                    } else {
                        output.push('\\');
                    }
                } else {
                    output.push('\\');
                }
            }
            '}' if nested => return source,
            '$' => {
                source = &source[1..];
                if let Some(after_brace) = source.strip_prefix('{') {
                    let digits_len = after_brace
                        .bytes()
                        .take_while(|byte| byte.is_ascii_digit())
                        .count();
                    assert!(
                        digits_len > 0,
                        "snippet {name:?} has invalid placeholder near `${{{after_brace}`"
                    );
                    let after_digits = &after_brace[digits_len..];
                    if let Some(after_colon) = after_digits.strip_prefix(':') {
                        let rest = expand_snippet_inner(name, after_colon, true, output);
                        source = rest.strip_prefix('}').unwrap_or_else(|| {
                            panic!("snippet {name:?} has unclosed placeholder in {source:?}")
                        });
                    } else if let Some(rest) = after_digits.strip_prefix('}') {
                        source = rest;
                    } else {
                        panic!(
                            "snippet {name:?} has unsupported placeholder near `${{{after_brace}`"
                        );
                    }
                } else {
                    let digits_len = source
                        .bytes()
                        .take_while(|byte| byte.is_ascii_digit())
                        .count();
                    assert!(
                        digits_len > 0,
                        "snippet {name:?} has unescaped `$` near `${source}` (escape literal `$` as `\\\\$` in JSON)"
                    );
                    source = &source[digits_len..];
                }
            }
            other => {
                output.push(other);
                source = &source[other.len_utf8()..];
            }
        }
    }
    output.shrink_to_fit();
    ""
}

#[test]
fn snippets_are_registered_for_bats_language() {
    let extension = read_toml("extension.toml");
    let language = read_toml("languages/bats/config.toml");
    let expected_stem = language["name"].as_str().unwrap().to_lowercase();

    let snippets_rel = extension["snippets"]
        .as_str()
        .expect("extension.toml must set `snippets`");
    let snippets_path = repo_path(snippets_rel);
    assert!(
        snippets_path.is_file(),
        "registered snippets file does not exist: {}",
        snippets_path.display()
    );
    assert_eq!(
        snippets_path.extension().and_then(|ext| ext.to_str()),
        Some("json")
    );
    assert_eq!(
        snippets_path.file_stem().and_then(|stem| stem.to_str()),
        Some(expected_stem.as_str()),
        "Zed matches extension snippets by lowercased language name"
    );
}

#[test]
fn snippets_follow_zed_schema_and_expand_to_valid_bats() {
    let snippets = read_snippets_json(&repo_path("snippets/bats.json"));
    assert!(!snippets.is_empty());

    let allowed_keys = HashSet::from(["prefix", "body", "description"]);
    let mut seen_prefixes = HashSet::new();

    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_bats::LANGUAGE.into())
        .unwrap();

    for (name, entry) in &snippets {
        let obj = entry
            .as_object()
            .unwrap_or_else(|| panic!("snippet {name:?} must be an object"));
        for key in obj.keys() {
            assert!(
                allowed_keys.contains(key.as_str()),
                "snippet {name:?} has unknown field {key:?}"
            );
        }

        let prefixes = prefixes_for(
            name,
            obj.get("prefix")
                .unwrap_or_else(|| panic!("snippet {name:?} is missing `prefix`")),
        );
        for prefix in prefixes {
            assert!(!prefix.is_empty(), "snippet {name:?} has an empty prefix");
            assert!(
                seen_prefixes.insert(prefix),
                "duplicate snippet prefix {prefix:?} (Zed stores snippets in a HashMap so shared prefixes have non-deterministic ordering)"
            );
        }

        let description = obj
            .get("description")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("snippet {name:?} must define a string `description`"));
        assert!(
            !description.is_empty(),
            "snippet {name:?} has an empty description"
        );

        let body = body_to_string(
            name,
            obj.get("body")
                .unwrap_or_else(|| panic!("snippet {name:?} is missing `body`")),
        );
        assert!(!body.is_empty(), "snippet {name:?} has an empty body");

        let expanded = expand_snippet(name, &body);
        let tree = parser.parse(&expanded, None).unwrap();
        assert!(
            !tree.root_node().has_error(),
            "expanded snippet {name:?} failed to parse as Bats:\n{expanded}\nsexp: {}",
            tree.root_node().to_sexp()
        );
    }
}

#[test]
fn run_snippet_expands_literal_bats_variables() {
    let snippets = read_snippets_json(&repo_path("snippets/bats.json"));
    let run_entry = &snippets["Run and check status and output"];
    let expanded = expand_snippet(
        "Run and check status and output",
        &body_to_string("run", &run_entry["body"]),
    );

    assert_eq!(
        expanded,
        "run command\n[ \"$status\" -eq 0 ]\n[ \"$output\" = \"expected\" ]\n"
    );
}
