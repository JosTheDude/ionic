//! Measures text while it is being parsed, so prompts, replies and code never
//! exist in any of our own structs. Only counts leave this file.

use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// Log fields change shape between rows and versions. A value of another shape
/// is read past and becomes the default instead of failing the whole row.
macro_rules! other_shapes {
    ($life:lifetime, $default:expr, $($visit:ident),+) => { $(other_shapes!(@$visit $life, $default);)+ };
    (@str $life:lifetime, $default:expr) => {
        fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok($default) }
    };
    (@seq $life:lifetime, $default:expr) => {
        fn visit_seq<A: SeqAccess<$life>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok($default)
        }
    };
    (@map $life:lifetime, $default:expr) => {
        fn visit_map<A: MapAccess<$life>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok($default)
        }
    };
    (@scalar $life:lifetime, $default:expr) => {
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok($default) }
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok($default) }
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok($default) }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok($default) }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok($default) }
    };
}

/// What a piece of user text turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Marker {
    #[default]
    Plain,
    /// "[Request interrupted by user]"
    Interrupt,
    /// `/model`, `!ls` and their output. No turn runs.
    Local,
    /// A slash command that starts a turn.
    Command,
    /// Written by a background task finishing.
    Task,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Text {
    pub words: u32,
    pub marker: Marker,
}

/// Blocks tools add to a prompt. Nobody typed or wrote these for this prompt.
const INJECTED: [&str; 4] = [
    "system-reminder",
    "pasted_content",
    "ide_opened_file",
    "ide_selection",
];

pub fn measure(text: &str) -> Text {
    let head = text.trim_start();
    let marker = if head.starts_with("[Request interrupted by user") {
        Marker::Interrupt
    } else if head.starts_with("<command-message>") {
        Marker::Command
    } else if ["<command-name>", "<local-command-", "<bash-"]
        .iter()
        .any(|p| head.starts_with(p))
    {
        Marker::Local
    } else if head.starts_with("<task-notification>") {
        Marker::Task
    } else {
        Marker::Plain
    };
    let words = match marker {
        Marker::Command => {
            between(head, "<command-args>", "</command-args>").map_or(1, |args| 1 + count(args))
        }
        Marker::Plain => count_typed(head),
        _ => 0,
    };
    Text { words, marker }
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &s[s.find(open)? + open.len()..];
    Some(&rest[..rest.find(close)?])
}

fn count(s: &str) -> u32 {
    s.split_whitespace().count().min(u32::MAX as usize) as u32
}

fn count_typed(mut s: &str) -> u32 {
    let mut words = 0;
    loop {
        let next = INJECTED
            .iter()
            .filter_map(|tag| {
                let start = s.find(&format!("<{tag}"))?;
                let close = start + s[start..].find(&format!("</{tag}"))?;
                Some((start, close + s[close..].find('>')? + 1))
            })
            .min();
        let Some((start, end)) = next else {
            return words + count(s);
        };
        words += count(&s[..start]);
        s = &s[end..];
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Text;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("text")
            }
            fn visit_str<E: de::Error>(self, s: &str) -> Result<Text, E> {
                Ok(measure(s))
            }
            other_shapes!('de, Text::default(), scalar, seq, map);
        }
        d.deserialize_any(V)
    }
}

/// Lines in a file body, or added and removed lines in a diff.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Body {
    pub lines: u32,
    pub added: u32,
    pub removed: u32,
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Body;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a file body or diff")
            }
            fn visit_str<E: de::Error>(self, s: &str) -> Result<Body, E> {
                let mut b = Body::default();
                // A `---`/`+++` header only appears before the first hunk; the
                // same characters inside a hunk are real changed lines.
                let mut in_header = s.starts_with("--- ") || s.starts_with("diff ");
                for line in s.lines() {
                    b.lines += 1;
                    in_header &= !line.starts_with("@@");
                    if !in_header {
                        b.added += u32::from(line.starts_with('+'));
                        b.removed += u32::from(line.starts_with('-'));
                    }
                }
                Ok(b)
            }
            other_shapes!('de, Body::default(), scalar, seq, map);
        }
        d.deserialize_any(V)
    }
}

/// One line of a diff that is already split into lines: 1, -1 or 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sign(pub i8);

impl<'de> Deserialize<'de> for Sign {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Sign;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a diff line")
            }
            fn visit_str<E: de::Error>(self, s: &str) -> Result<Sign, E> {
                Ok(Sign(match s.as_bytes().first() {
                    Some(b'+') => 1,
                    Some(b'-') => -1,
                    _ => 0,
                }))
            }
            other_shapes!('de, Sign(0), scalar, seq, map);
        }
        d.deserialize_any(V)
    }
}

/// `Some` when the value is an object, `None` for anything else. Log fields
/// such as `toolUseResult` are an object in one row and a string in the next.
#[derive(Debug)]
pub struct Obj<T>(pub Option<T>);

impl<T> Default for Obj<T> {
    fn default() -> Self {
        Obj(None)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Obj<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = Obj<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Obj<T>, A::Error> {
                T::deserialize(de::value::MapAccessDeserializer::new(map)).map(|v| Obj(Some(v)))
            }
            other_shapes!('de, Obj(None), scalar, seq, str);
        }
        d.deserialize_any(V(std::marker::PhantomData))
    }
}

/// A message body: either a string or a list of typed blocks.
#[derive(Debug, Default, PartialEq)]
pub struct Content {
    pub text: Text,
    pub tool_result: bool,
}

#[derive(serde::Deserialize)]
struct Block {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    text: Text,
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("message content")
            }
            fn visit_str<E: de::Error>(self, s: &str) -> Result<Content, E> {
                Ok(Content {
                    text: measure(s),
                    tool_result: false,
                })
            }
            other_shapes!('de, Content::default(), scalar, map);
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
                let mut out = Content::default();
                while let Some(Obj(block)) = seq.next_element::<Obj<Block>>()? {
                    let Some(block) = block else { continue };
                    out.tool_result |= block.kind == "tool_result";
                    if block.kind.eq_ignore_ascii_case("text") {
                        out.text.words = out.text.words.saturating_add(block.text.words);
                        if out.text.marker == Marker::Plain {
                            out.text.marker = block.text.marker;
                        }
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_what_a_person_wrote() {
        assert_eq!(measure("fix the login page").words, 4);
        assert_eq!(
            measure("look <pasted_content id=\"a\">x y z</pasted_content id=\"a\"> here").words,
            2
        );
        assert_eq!(measure("<system-reminder>a b</system-reminder>go").words, 1);
        assert_eq!(measure("why is <system-reminder broken").words, 4);
        let cmd =
            measure("<command-message>ship</command-message>\n<command-args>it now</command-args>");
        assert_eq!((cmd.words, cmd.marker), (3, Marker::Command));
        assert_eq!(
            measure("[Request interrupted by user for tool use]").marker,
            Marker::Interrupt
        );
        assert_eq!(
            measure("<local-command-stdout>hi</local-command-stdout>").marker,
            Marker::Local
        );
    }

    #[test]
    fn diffs_and_mixed_shapes() {
        let b: Body =
            serde_json::from_str(r#""--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n+++z\n""#).unwrap();
        assert_eq!((b.added, b.removed), (2, 1));
        let c: Content =
            serde_json::from_str(r#"[{"type":"text","text":"a b"},"odd",{"type":"image"}]"#)
                .unwrap();
        assert_eq!(c.text.words, 2);
        assert!(
            serde_json::from_str::<Obj<Block>>("[1,{}]")
                .unwrap()
                .0
                .is_none()
        );
    }
}
