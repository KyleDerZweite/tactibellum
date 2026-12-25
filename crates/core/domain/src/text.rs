//! Messages that the interface can translate.
//!
//! Core crates write English. The English template is the lookup key in `data/i18n/<language>`,
//! so a message only has to be marked here: [`msg!`](crate::msg) for a fixed string and
//! [`text!`](crate::text) for one with arguments.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

/// An English template with its arguments. [`fmt::Display`] renders the English text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Text {
    template: Cow<'static, str>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<TextArg>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextArg {
    /// A name or number that reads the same in every language.
    Verbatim(String),
    /// A message that is translated on its own.
    Text(Text),
}

impl Text {
    /// Build messages with [`text!`](crate::text), which marks the template for translation.
    pub fn new(template: &'static str, args: Vec<TextArg>) -> Self {
        Self {
            template: Cow::Borrowed(template),
            args,
        }
    }

    /// Render with every template passed through `translate`.
    pub fn render<'a>(&'a self, translate: &impl Fn(&'a str) -> &'a str) -> String {
        let args: Vec<Cow<'_, str>> = self
            .args
            .iter()
            .map(|arg| match arg {
                TextArg::Verbatim(value) => Cow::Borrowed(value.as_str()),
                TextArg::Text(text) => Cow::Owned(text.render(translate)),
            })
            .collect();
        fill_template(translate(&self.template), &args)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.render(&|template| template))
    }
}

/// Replace `{}` with the next argument and `{0}`, `{1}`, ... with that argument.
///
/// A placeholder without an argument stays visible. Arguments are never expanded themselves.
pub fn fill_template(template: &str, args: &[impl AsRef<str>]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    let mut next = 0;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('}') else { break };
        let name = &rest[1..end];
        let index = if name.is_empty() {
            next += 1;
            Some(next - 1)
        } else {
            name.parse().ok()
        };
        match index.and_then(|index: usize| args.get(index)) {
            Some(arg) => out.push_str(arg.as_ref()),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

impl From<Text> for TextArg {
    fn from(value: Text) -> Self {
        Self::Text(value)
    }
}

impl From<&Text> for TextArg {
    fn from(value: &Text) -> Self {
        Self::Text(value.clone())
    }
}

macro_rules! verbatim {
    ($($ty:ty),*) => {$(
        impl From<$ty> for TextArg {
            fn from(value: $ty) -> Self {
                Self::Verbatim(value.to_string())
            }
        }
    )*};
}
verbatim!(
    &str, &String, String, char, i32, i64, u8, u32, u64, usize, f64
);

/// Mark a fixed English string for translation. Expands to the string itself.
#[macro_export]
macro_rules! msg {
    ($text:literal) => {
        $text
    };
}

/// Build a [`Text`]: `text!("Enemy {} has no {}", unit, tech)`.
///
/// Write numbers with `format!` first when they need a precision, and wrap words that need a
/// translation of their own in another `text!`.
#[macro_export]
macro_rules! text {
    ($template:literal $(, $arg:expr)* $(,)?) => {
        $crate::text::Text::new($template, vec![$($crate::text::TextArg::from($arg)),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_english_and_translated_text() {
        let text = text!(
            "Base attack of {} cannot target {}",
            "Fortress",
            text!("air")
        );
        assert_eq!(
            text.to_string(),
            "Base attack of Fortress cannot target air"
        );
        let german = text.render(&|template| match template {
            "air" => "Luft",
            _ => "{1} ist für {0} nicht erreichbar",
        });
        assert_eq!(german, "Luft ist für Fortress nicht erreichbar");
    }

    #[test]
    fn arguments_with_braces_and_missing_arguments_stay_as_they_are() {
        assert_eq!(fill_template("{} and {}", &["{}"]), "{} and {}");
        assert_eq!(fill_template("open {", &["x"]), "open {");
    }

    #[test]
    fn survives_serialization() {
        let text = text!("Buy {} @ {}", "Fang", text!("Front edge"));
        let json = serde_json::to_string(&text).unwrap();
        assert_eq!(serde_json::from_str::<Text>(&json).unwrap(), text);
    }
}
