//! XML-RPC codec, compatible with rtorrent's tinyxml2 backend.
//!
//! rtorrent's parser is strict: it reads the first child node of `<value>` as the type, so
//! output is compact (no whitespace between elements), strings are always wrapped in an
//! explicit `<string>`, and an empty `<value></value>` is never emitted.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use quick_xml::Reader;
use quick_xml::events::{BytesRef, Event};

use crate::{Error, Result, Value};

pub const CONTENT_TYPE: &str = "text/xml";

// ---------------------------------------------------------------- encoding

/// Encode a `methodCall` document.
pub fn encode_call(method: &str, params: &[Value]) -> Result<String> {
    let mut out = String::with_capacity(128 + params.len() * 32);
    out.push_str("<?xml version=\"1.0\"?><methodCall><methodName>");
    escape_into(&mut out, method);
    out.push_str("</methodName><params>");
    for p in params {
        out.push_str("<param>");
        encode_value(&mut out, p)?;
        out.push_str("</param>");
    }
    out.push_str("</params></methodCall>");
    Ok(out)
}

/// Encode a successful `methodResponse` document (server side, used by the mock).
pub fn encode_response(value: &Value) -> Result<String> {
    let mut out = String::from("<?xml version=\"1.0\"?><methodResponse><params><param>");
    encode_value(&mut out, value)?;
    out.push_str("</param></params></methodResponse>");
    Ok(out)
}

/// Encode a fault `methodResponse` document (server side, used by the mock).
pub fn encode_fault(code: i64, message: &str) -> String {
    let fault = fault_struct(code, message);
    let mut out = String::from("<?xml version=\"1.0\"?><methodResponse><fault>");
    encode_value(&mut out, &fault).expect("fault struct is always encodable");
    out.push_str("</fault></methodResponse>");
    out
}

/// The struct XML-RPC uses for faults, both top-level and inside `system.multicall` results.
pub fn fault_struct(code: i64, message: &str) -> Value {
    Value::Struct(vec![
        ("faultCode".into(), Value::Int(code)),
        ("faultString".into(), Value::String(message.into())),
    ])
}

fn encode_value(out: &mut String, v: &Value) -> Result<()> {
    out.push_str("<value>");
    match v {
        Value::Int(i) => {
            let _ = write!(out, "<i8>{i}</i8>");
        }
        Value::Bool(b) => {
            let _ = write!(out, "<boolean>{}</boolean>", *b as u8);
        }
        Value::Double(d) => {
            if !d.is_finite() {
                return Err(Error::Encode("non-finite double"));
            }
            let _ = write!(out, "<double>{d}</double>");
        }
        Value::String(s) => {
            out.push_str("<string>");
            escape_into(out, s);
            out.push_str("</string>");
        }
        Value::Base64(bytes) => {
            out.push_str("<base64>");
            B64.encode_string(bytes, out);
            out.push_str("</base64>");
        }
        Value::Array(items) => {
            out.push_str("<array><data>");
            for item in items {
                encode_value(out, item)?;
            }
            out.push_str("</data></array>");
        }
        Value::Struct(members) => {
            out.push_str("<struct>");
            for (name, value) in members {
                out.push_str("<member><name>");
                escape_into(out, name);
                out.push_str("</name>");
                encode_value(out, value)?;
                out.push_str("</member>");
            }
            out.push_str("</struct>");
        }
    }
    out.push_str("</value>");
    Ok(())
}

fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

// ---------------------------------------------------------------- decoding

/// Decode a `methodResponse`. A `<fault>` becomes [`Error::Fault`].
pub fn decode_response(xml: &[u8]) -> Result<Value> {
    let mut p = Parser::new(xml);
    p.expect_start("methodResponse")?;
    match p.next_tag()? {
        Tag::Start(name) if name == "params" => {
            p.expect_start("param")?;
            p.expect_start("value")?;
            let v = p.value_body()?;
            p.expect_end("param")?;
            p.expect_end("params")?;
            Ok(v)
        }
        Tag::Start(name) if name == "fault" => {
            p.expect_start("value")?;
            let v = p.value_body()?;
            Err(fault_from_struct(&v))
        }
        other => Err(Error::decode(format!(
            "expected <params> or <fault>, got {other:?}"
        ))),
    }
}

/// Decode a `methodCall` into its method name and parameters (server side, used by the mock).
pub fn decode_call(xml: &[u8]) -> Result<(String, Vec<Value>)> {
    let mut p = Parser::new(xml);
    p.expect_start("methodCall")?;
    p.expect_start("methodName")?;
    let method = p.text_until_end("methodName")?;
    let mut params = Vec::new();
    match p.next_tag()? {
        Tag::Start(name) if name == "params" => loop {
            match p.next_tag()? {
                Tag::Start(name) if name == "param" => {
                    p.expect_start("value")?;
                    params.push(p.value_body()?);
                    p.expect_end("param")?;
                }
                Tag::End(name) if name == "params" => break,
                other => return Err(Error::decode(format!("unexpected {other:?} in <params>"))),
            }
        },
        Tag::Empty(name) if name == "params" => {}
        Tag::End(name) if name == "methodCall" => return Ok((method, params)),
        other => {
            return Err(Error::decode(format!(
                "unexpected {other:?} after <methodName>"
            )));
        }
    }
    Ok((method, params))
}

/// One item of a `system.multicall` result: `[value]` on success, a fault struct otherwise.
pub fn multicall_item(item: Value) -> Result<Value> {
    match item {
        Value::Array(mut one) if one.len() == 1 => Ok(one.pop().unwrap()),
        s @ Value::Struct(_) => Err(fault_from_struct(&s)),
        other => Err(Error::decode(format!(
            "unexpected multicall item {other:?}"
        ))),
    }
}

/// Turn a `{faultCode, faultString}` struct into an error.
pub fn fault_from_struct(v: &Value) -> Error {
    Error::Fault {
        code: v.get("faultCode").and_then(Value::as_i64).unwrap_or(0),
        message: v
            .get("faultString")
            .and_then(Value::as_str)
            .unwrap_or("unknown fault")
            .to_owned(),
    }
}

#[derive(Debug)]
enum Tag {
    Start(String),
    End(String),
    Empty(String),
}

struct Parser<'a> {
    reader: Reader<&'a [u8]>,
}

impl<'a> Parser<'a> {
    fn new(xml: &'a [u8]) -> Self {
        Self {
            reader: Reader::from_reader(xml),
        }
    }

    /// Next structural tag, skipping declarations, comments and whitespace.
    fn next_tag(&mut self) -> Result<Tag> {
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                Event::Start(e) => return Ok(Tag::Start(name_of(e.name().as_ref()))),
                Event::End(e) => return Ok(Tag::End(name_of(e.name().as_ref()))),
                Event::Empty(e) => return Ok(Tag::Empty(name_of(e.name().as_ref()))),
                Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => continue,
                Event::Text(t) => {
                    return Err(Error::decode(format!(
                        "unexpected text {:?}",
                        String::from_utf8_lossy(&t)
                    )));
                }
                Event::Eof => return Err(Error::decode("unexpected end of document")),
                _ => continue,
            }
        }
    }

    fn expect_start(&mut self, want: &str) -> Result<()> {
        match self.next_tag()? {
            Tag::Start(name) if name == want => Ok(()),
            other => Err(Error::decode(format!("expected <{want}>, got {other:?}"))),
        }
    }

    fn expect_end(&mut self, want: &str) -> Result<()> {
        match self.next_tag()? {
            Tag::End(name) if name == want => Ok(()),
            other => Err(Error::decode(format!("expected </{want}>, got {other:?}"))),
        }
    }

    /// Collect (unescaped) text and CDATA until the closing tag.
    fn text_until_end(&mut self, tag: &str) -> Result<String> {
        let mut text = String::new();
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                Event::Text(t) => text.push_str(&t.decode().map_err(xml_err)?),
                Event::GeneralRef(r) => push_ref(&mut text, &r)?,
                Event::CData(c) => text.push_str(&String::from_utf8_lossy(&c)),
                Event::End(e) if e.name().as_ref() == tag.as_bytes() => return Ok(text),
                Event::Eof => return Err(Error::decode(format!("unterminated <{tag}>"))),
                Event::Comment(_) => {}
                other => return Err(Error::decode(format!("unexpected {other:?} in <{tag}>"))),
            }
        }
    }

    /// Parse the contents of a `<value>` whose start tag was just consumed, through `</value>`.
    fn value_body(&mut self) -> Result<Value> {
        let mut untyped = String::new();
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                // `<value>text</value>` is an untyped string.
                Event::Text(t) => untyped.push_str(&t.decode().map_err(xml_err)?),
                Event::GeneralRef(r) => push_ref(&mut untyped, &r)?,
                Event::End(e) if e.name().as_ref() == b"value" => {
                    return Ok(Value::String(untyped));
                }
                Event::Start(e) => {
                    let tag = name_of(e.name().as_ref());
                    let v = self.typed(&tag)?;
                    self.expect_end("value")?;
                    return Ok(v);
                }
                Event::Empty(e) => {
                    let v = empty_typed(&name_of(e.name().as_ref()))?;
                    self.expect_end("value")?;
                    return Ok(v);
                }
                Event::Eof => return Err(Error::decode("unterminated <value>")),
                _ => {}
            }
        }
    }

    fn typed(&mut self, tag: &str) -> Result<Value> {
        Ok(match tag {
            "string" => Value::String(self.text_until_end(tag)?),
            "i4" | "i8" | "int" | "ex:i8" => {
                let t = self.text_until_end(tag)?;
                Value::Int(
                    t.trim()
                        .parse()
                        .map_err(|_| Error::decode(format!("bad int {t:?}")))?,
                )
            }
            "boolean" => match self.text_until_end(tag)?.trim() {
                "1" => Value::Bool(true),
                "0" => Value::Bool(false),
                t => return Err(Error::decode(format!("bad boolean {t:?}"))),
            },
            "double" => {
                let t = self.text_until_end(tag)?;
                Value::Double(
                    t.trim()
                        .parse()
                        .map_err(|_| Error::decode(format!("bad double {t:?}")))?,
                )
            }
            "base64" => {
                let t = self.text_until_end(tag)?;
                let compact: String = t.chars().filter(|c| !c.is_ascii_whitespace()).collect();
                Value::Base64(
                    B64.decode(compact)
                        .map_err(|e| Error::decode(format!("bad base64: {e}")))?,
                )
            }
            "nil" | "ex:nil" => {
                self.expect_end(tag)?;
                Value::String(String::new())
            }
            "array" => {
                let mut items = Vec::new();
                match self.next_tag()? {
                    Tag::Start(name) if name == "data" => loop {
                        match self.next_tag()? {
                            Tag::Start(name) if name == "value" => items.push(self.value_body()?),
                            Tag::End(name) if name == "data" => break,
                            other => {
                                return Err(Error::decode(format!(
                                    "unexpected {other:?} in <data>"
                                )));
                            }
                        }
                    },
                    Tag::Empty(name) if name == "data" => {}
                    other => return Err(Error::decode(format!("expected <data>, got {other:?}"))),
                }
                self.expect_end("array")?;
                Value::Array(items)
            }
            "struct" => {
                let mut members = Vec::new();
                loop {
                    match self.next_tag()? {
                        Tag::Start(name) if name == "member" => {
                            self.expect_start("name")?;
                            let key = self.text_until_end("name")?;
                            self.expect_start("value")?;
                            members.push((key, self.value_body()?));
                            self.expect_end("member")?;
                        }
                        Tag::End(name) if name == "struct" => break,
                        other => {
                            return Err(Error::decode(format!("unexpected {other:?} in <struct>")));
                        }
                    }
                }
                Value::Struct(members)
            }
            other => return Err(Error::decode(format!("unsupported value type <{other}>"))),
        })
    }
}

fn empty_typed(tag: &str) -> Result<Value> {
    Ok(match tag {
        "string" | "nil" | "ex:nil" => Value::String(String::new()),
        "base64" => Value::Base64(Vec::new()),
        "array" => Value::Array(Vec::new()),
        "struct" => Value::Struct(Vec::new()),
        other => return Err(Error::decode(format!("empty <{other}/> has no value"))),
    })
}

/// Append an entity reference (quick-xml reports `&amp;` / `&#38;` as separate events).
pub(crate) fn push_ref(out: &mut String, r: &BytesRef<'_>) -> Result<()> {
    if let Some(c) = r.resolve_char_ref().map_err(xml_err)? {
        out.push(c);
        return Ok(());
    }
    out.push(match r.as_ref() {
        b"amp" => '&',
        b"lt" => '<',
        b"gt" => '>',
        b"quot" => '"',
        b"apos" => '\'',
        other => {
            return Err(Error::decode(format!(
                "unknown entity &{};",
                String::from_utf8_lossy(other)
            )));
        }
    });
    Ok(())
}

fn name_of(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).into_owned()
}

fn xml_err(e: impl std::fmt::Display) -> Error {
    Error::decode(format!("xml: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        Value::Array(vec![
            Value::Int(-42),
            Value::Int(i64::MAX),
            Value::Bool(true),
            Value::Double(1.5),
            Value::String("a <b> & c".into()),
            Value::String(String::new()),
            Value::base64(vec![0u8, 1, 2, 255]),
            Value::Struct(vec![("k".into(), Value::Array(vec![]))]),
        ])
    }

    #[test]
    fn response_round_trip() {
        let xml = encode_response(&sample()).unwrap();
        assert_eq!(decode_response(xml.as_bytes()).unwrap(), sample());
    }

    #[test]
    fn call_round_trip() {
        let params = vec![Value::from(""), Value::from("main"), Value::from("d.hash=")];
        let xml = encode_call("d.multicall2", &params).unwrap();
        let (method, decoded) = decode_call(xml.as_bytes()).unwrap();
        assert_eq!(method, "d.multicall2");
        assert_eq!(decoded, params);
    }

    #[test]
    fn output_is_compact_and_explicitly_typed() {
        let xml = encode_call("load.raw", &[Value::from("")]).unwrap();
        assert!(!xml.contains("> <") && !xml.contains(">\n"));
        assert!(xml.contains("<value><string></string></value>"));
    }

    #[test]
    fn fault_becomes_error() {
        let xml = encode_fault(-506, "Method 'x' not defined");
        match decode_response(xml.as_bytes()) {
            Err(Error::Fault { code, message }) => {
                assert_eq!(code, -506);
                assert_eq!(message, "Method 'x' not defined");
            }
            other => panic!("expected fault, got {other:?}"),
        }
    }

    #[test]
    fn accepts_pretty_printed_and_untyped_input() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<methodResponse>
  <params>
    <param>
      <value><array><data>
        <value>plain &amp; simple</value>
        <value><i4>7</i4></value>
        <value><string/></value>
        <value></value>
      </data></array></value>
    </param>
  </params>
</methodResponse>"#;
        assert_eq!(
            decode_response(xml).unwrap(),
            Value::Array(vec![
                Value::from("plain & simple"),
                Value::Int(7),
                Value::from(""),
                Value::from(""),
            ])
        );
    }

    #[test]
    fn entities_and_char_refs() {
        let xml = b"<methodResponse><params><param><value><string>a &amp; b &lt;&#38;&#x41;&quot;&apos;&gt;</string></value></param></params></methodResponse>";
        assert_eq!(decode_response(xml).unwrap(), Value::from("a & b <&A\"'>"));
        assert!(decode_response(b"<methodResponse><params><param><value><string>&nope;</string></value></param></params></methodResponse>").is_err());
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_response(b"<html>nope</html>").is_err());
        assert!(decode_response(b"").is_err());
        assert!(decode_response(b"<methodResponse><params><param><value><i8>x</i8>").is_err());
    }
}
