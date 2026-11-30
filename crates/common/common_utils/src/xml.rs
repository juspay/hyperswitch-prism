//! XML (de)serialization through `quick-xml`, with the wire behaviour of quick-xml 0.31.
//!
//! Connectors must call these instead of `quick_xml::se` / `quick_xml::de` directly.
//! quick-xml 0.31 -> 0.41 changed two defaults that would otherwise alter what we send and
//! what we read:
//!
//! - **Escaping.** 0.41 stopped escaping `'` and `"` in text (and `'` in attributes).
//!   [`to_string`] / [`to_string_with_root`] use [`QuoteLevel::Full`] so request bodies stay
//!   byte-for-byte what 0.31 produced.
//! - **Trimming.** 0.31 trimmed surrounding whitespace from every text value
//!   (`<msg> DECLINED </msg>` -> `"DECLINED"`); 0.41 keeps it. The reader's own
//!   `trim_text(true)` is not a substitute: 0.41 splits text at entity references, so it
//!   would also eat the spaces around them (`A &amp; B` -> `"A&B"`). [`from_str`] instead
//!   trims each text value as a whole before deserializing.

use std::borrow::Cow;

use quick_xml::{
    events::{BytesText, Event},
    se::{QuoteLevel, Serializer},
    Reader, Writer,
};
pub use quick_xml::{DeError, SeError};
use serde::{de::DeserializeOwned, Serialize};

/// Serialize `value` to XML, escaping all five special characters as quick-xml 0.31 did.
pub fn to_string<T>(value: &T) -> Result<String, SeError>
where
    T: ?Sized + Serialize,
{
    serialize(None, value)
}

/// Like [`to_string`], wrapping the output in a `root_tag` element.
pub fn to_string_with_root<T>(root_tag: &str, value: &T) -> Result<String, SeError>
where
    T: ?Sized + Serialize,
{
    serialize(Some(root_tag), value)
}

fn serialize<T>(root_tag: Option<&str>, value: &T) -> Result<String, SeError>
where
    T: ?Sized + Serialize,
{
    let mut buffer = String::new();
    let mut serializer = Serializer::with_root(&mut buffer, root_tag)?;
    serializer.set_quote_level(QuoteLevel::Full);
    value.serialize(serializer)?;
    Ok(buffer)
}

/// Deserialize XML into `T`, trimming surrounding whitespace from text values as quick-xml
/// 0.31 did.
pub fn from_str<T>(xml: &str) -> Result<T, DeError>
where
    T: DeserializeOwned,
{
    quick_xml::de::from_str(&trim_text_values(xml)?)
}

/// Rewrite `xml` with leading/trailing whitespace removed from each text value.
///
/// A text value is a run of `Text` and entity-reference (`GeneralRef`) events; only the
/// outer ends of the run are trimmed, so whitespace next to an entity in the middle of a
/// value is kept. Everything else is written back unchanged.
fn trim_text_values(xml: &str) -> Result<String, DeError> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Vec::with_capacity(xml.len()));
    let mut run: Vec<Event<'_>> = Vec::new();

    loop {
        let event = reader.read_event()?;
        if matches!(event, Event::Text(_) | Event::GeneralRef(_)) {
            run.push(event);
            continue;
        }

        trim_run(&mut run)?;
        for piece in run.drain(..) {
            writer.write_event(piece).map_err(quick_xml::Error::from)?;
        }

        if matches!(event, Event::Eof) {
            break;
        }
        writer.write_event(event).map_err(quick_xml::Error::from)?;
    }

    String::from_utf8(writer.into_inner()).map_err(|error| DeError::Custom(error.to_string()))
}

fn is_xml_whitespace(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\r' | '\n')
}

fn trim_run(run: &mut Vec<Event<'_>>) -> Result<(), DeError> {
    while let Some(Event::Text(text)) = run.first_mut() {
        let trimmed = as_str(text)?
            .trim_start_matches(is_xml_whitespace)
            .to_owned();
        if trimmed.is_empty() {
            run.remove(0);
        } else {
            *text = BytesText::from_escaped(Cow::Owned(trimmed));
            break;
        }
    }
    while let Some(Event::Text(text)) = run.last_mut() {
        let trimmed = as_str(text)?.trim_end_matches(is_xml_whitespace).to_owned();
        if trimmed.is_empty() {
            run.pop();
        } else {
            *text = BytesText::from_escaped(Cow::Owned(trimmed));
            break;
        }
    }
    Ok(())
}

fn as_str<'t>(text: &'t BytesText<'_>) -> Result<&'t str, DeError> {
    std::str::from_utf8(text.as_ref()).map_err(|error| DeError::Custom(error.to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Message {
        #[serde(rename = "@lang")]
        lang: String,
        #[serde(rename = "$text")]
        text: String,
    }

    #[test]
    fn escapes_all_special_characters() {
        let message = Message {
            lang: "it's".into(),
            text: "Tom's \"quote\" & <tag>".into(),
        };
        assert_eq!(
            to_string_with_root("msg", &message).unwrap(),
            "<msg lang=\"it&apos;s\">Tom&apos;s &quot;quote&quot; &amp; &lt;tag&gt;</msg>"
        );
    }

    #[test]
    fn trims_text_values_as_a_whole() {
        let parsed: serde_json::Value =
            from_str("<r>\n  <a>  lead &amp; mid  &lt;  tail  </a>\n  <b> DECLINED </b>\n</r>")
                .unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({
                "a": { "$text": "lead & mid  <  tail" },
                "b": { "$text": "DECLINED" },
            })
        );
    }

    #[test]
    fn keeps_entity_only_and_cdata_values() {
        let parsed: serde_json::Value =
            from_str("<r><a>&amp;</a><b><![CDATA[ a < b ]]></b><c/></r>").unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({ "a": { "$text": "&" }, "b": { "$text": " a < b " }, "c": {} })
        );
    }

    #[test]
    fn round_trips_typed_values() {
        let message: Message = from_str("<msg lang=\"en\">  Tom &amp; Jerry  </msg>").unwrap();
        assert_eq!(
            message,
            Message {
                lang: "en".into(),
                text: "Tom & Jerry".into()
            }
        );
    }
}
