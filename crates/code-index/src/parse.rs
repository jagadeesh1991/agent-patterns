//! Finds functions, types and calls with tree-sitter.

use anyhow::{Context, Result};
use tree_sitter::{Node, Parser};

use crate::File;

/// A function, type, constant or macro.
#[derive(Clone, Debug)]
pub struct Item {
    pub file: usize,
    /// First and last line, without doc comments and attributes.
    pub start: usize,
    pub end: usize,
    pub name: String,
    /// The type or trait that a method belongs to.
    pub owner: Option<String>,
    pub is_fn: bool,
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    /// `Glob` in `Glob::new()`. Unknown for `x.new()`.
    pub owner: Option<String>,
    /// `self.new()`, so the type is the one that the caller belongs to.
    pub on_self: bool,
}

impl Item {
    pub fn qualified(&self) -> String {
        match &self.owner {
            Some(owner) => format!("{owner}::{}", self.name),
            None => self.name.clone(),
        }
    }

    /// The doc comment, without the `///`.
    pub fn doc(&self, files: &[File]) -> Vec<String> {
        let above = files[self.file].lines[..self.start].iter().rev();
        let mut doc: Vec<String> = above
            .map(|line| line.trim())
            .take_while(|line| line.starts_with("///") || line.starts_with("#["))
            .filter_map(|line| Some(line.strip_prefix("///")?.trim().to_owned()))
            .collect();
        doc.reverse();
        doc
    }
}

/// All items outside of tests.
pub fn items(files: &[File]) -> Result<Vec<Item>> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
    let mut items = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let text = file.lines.join("\n");
        let tree = parser.parse(&text, None).context("parser gave up")?;
        let mut walk = Walk {
            file: index,
            text: &text,
            items: &mut items,
        };
        walk.children(tree.root_node(), None);
    }
    Ok(items)
}

struct Walk<'a> {
    file: usize,
    text: &'a str,
    items: &'a mut Vec<Item>,
}

impl Walk<'_> {
    fn text(&self, node: Node) -> String {
        self.text[node.byte_range()].to_owned()
    }

    fn field(&self, node: Node, name: &str) -> Option<String> {
        Some(self.text(node.child_by_field_name(name)?))
    }

    fn children(&mut self, node: Node, owner: Option<&str>) {
        let mut is_test = false;
        for child in node.named_children(&mut node.walk()) {
            match child.kind() {
                "attribute_item" => {
                    let text = self.text(child);
                    is_test |= text == "#[test]" || text == "#[cfg(test)]";
                    continue;
                }
                "line_comment" | "block_comment" => continue,
                _ if is_test => {}
                "mod_item" | "impl_item" | "trait_item" => self.container(child, owner),
                "function_item" | "function_signature_item" => self.item(child, owner, true),
                "struct_item" | "enum_item" | "union_item" | "type_item" | "const_item"
                | "static_item" | "macro_definition" => self.item(child, owner, false),
                _ => {}
            }
            is_test = false;
        }
    }

    fn container(&mut self, node: Node, owner: Option<&str>) {
        let name = match node.kind() {
            // Without type parameters: `Glob` for `impl<'a> Glob<'a>`.
            "impl_item" => self
                .field(node, "type")
                .map(|t| t.split('<').next().unwrap_or_default().to_owned()),
            "trait_item" => self.field(node, "name"),
            _ => owner.map(str::to_owned),
        };
        if let Some(body) = node.child_by_field_name("body") {
            self.children(body, name.as_deref());
        }
    }

    fn item(&mut self, node: Node, owner: Option<&str>, is_fn: bool) {
        let mut calls = Vec::new();
        if is_fn {
            self.calls(node, &mut calls);
        }
        self.items.push(Item {
            file: self.file,
            start: node.start_position().row,
            end: node.end_position().row,
            name: self.field(node, "name").unwrap_or_default(),
            owner: owner.map(str::to_owned),
            is_fn,
            calls,
        });
    }

    fn calls(&self, node: Node, calls: &mut Vec<Call>) {
        if node.kind() == "call_expression"
            && let Some(mut function) = node.child_by_field_name("function")
        {
            if function.kind() == "generic_function"
                && let Some(inner) = function.child_by_field_name("function")
            {
                function = inner;
            }
            let on_self = function.kind() == "field_expression"
                && self.field(function, "value").as_deref() == Some("self");
            let call = match function.kind() {
                "identifier" => Some((self.text(function), None)),
                "field_expression" => self.field(function, "field").map(|name| (name, None)),
                "scoped_identifier" => {
                    let owner = self.field(function, "path").map(|path| {
                        let path = path.split('<').next().unwrap_or_default();
                        path.rsplit("::").next().unwrap_or_default().to_owned()
                    });
                    self.field(function, "name").map(|name| (name, owner))
                }
                _ => None,
            };
            calls.extend(call.map(|(name, owner)| Call {
                name,
                owner,
                on_self,
            }));
        }
        for child in node.named_children(&mut node.walk()) {
            self.calls(child, calls);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_items_calls_and_docs_but_no_tests() {
        let source = r#"
/// Makes one.
/// More text.
#[inline]
pub fn make() -> Glob { Glob::new::<u8>(helper(1)).build() }

impl<'a> Glob<'a> {
    fn build(&self) {}
}

#[cfg(test)]
mod tests { fn hidden() {} }

struct Glob;
"#;
        let files = [File {
            path: "a.rs".into(),
            lines: source.lines().map(str::to_owned).collect(),
        }];
        let items = items(&files).unwrap();
        let names: Vec<String> = items.iter().map(Item::qualified).collect();
        assert_eq!(names, ["make", "Glob::build", "Glob"]);
        assert_eq!(items[0].doc(&files), ["Makes one.", "More text."]);
        let mut calls: Vec<&str> = items[0].calls.iter().map(|c| c.name.as_str()).collect();
        calls.sort();
        assert_eq!(calls, ["build", "helper", "new"]);
        let new = items[0].calls.iter().find(|c| c.name == "new").unwrap();
        assert_eq!(new.owner.as_deref(), Some("Glob"));
        // Line 1 is a doc comment, line 4 the function.
        assert_eq!(files[0].visible(1), None);
        assert!(files[0].visible(4).is_some());
    }
}
