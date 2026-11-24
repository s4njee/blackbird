//! Streaming decoders for multicall results (`d.multicall2`, `t/f/p.multicall`): a list of
//! rows of scalars, delivered cell by cell to a [`RowSink`] without building a [`Value`]
//! tree. This is the hot path for polling thousands of torrents (plan E1.3).
//!
//! [`Value`]: crate::Value

use std::cell::RefCell;
use std::fmt;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::{Error, Protocol, Result, xmlrpc};

/// One scalar cell. rtorrent only returns integers and strings in multicall rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell<'a> {
    Int(i64),
    Str(&'a str),
}

impl<'a> Cell<'a> {
    pub fn int(self) -> Result<i64> {
        match self {
            Cell::Int(i) => Ok(i),
            Cell::Str(s) => Err(Error::decode(format!(
                "expected an integer, got string {s:?}"
            ))),
        }
    }

    pub fn str(self) -> Result<&'a str> {
        match self {
            Cell::Str(s) => Ok(s),
            Cell::Int(i) => Err(Error::decode(format!("expected a string, got integer {i}"))),
        }
    }
}

/// Receives rows as they are decoded.
pub trait RowSink {
    /// Cell `col` of the current row.
    fn cell(&mut self, col: usize, cell: Cell<'_>) -> Result<()>;
    /// The current row is complete with `cols` cells.
    fn end_row(&mut self, cols: usize) -> Result<()>;
}

/// Decode a multicall response body; returns the number of rows.
pub fn decode(protocol: Protocol, body: &[u8], sink: &mut impl RowSink) -> Result<usize> {
    match protocol {
        Protocol::Xml => decode_xml(body, sink),
        Protocol::Json => decode_json(body, sink),
    }
}

// ---------------------------------------------------------------- XML

/// Decode `<methodResponse><params><param><value><array><data>` of row arrays.
pub fn decode_xml(body: &[u8], sink: &mut impl RowSink) -> Result<usize> {
    let mut x = XmlRows {
        reader: Reader::from_reader(body),
        text: String::new(),
    };
    x.start(N::MethodResponse)?;
    match x.tag()? {
        Tag::Start(N::Params) => {}
        Tag::Start(N::Fault) => {
            // Rare path: reuse the tree decoder for the fault struct.
            return Err(xmlrpc::decode_response(body)
                .err()
                .unwrap_or_else(|| Error::decode("bad fault")));
        }
        other => return Err(Error::decode(format!("expected <params>, got {other:?}"))),
    }
    x.start(N::Param)?;
    x.start(N::Value)?;
    x.start(N::Array)?;
    let mut rows = 0;
    match x.tag()? {
        Tag::Empty(N::Data) => {}
        Tag::Start(N::Data) => loop {
            match x.tag()? {
                Tag::Start(N::Value) => {
                    x.row(sink)?;
                    rows += 1;
                }
                Tag::End(N::Data) => break,
                other => return Err(Error::decode(format!("unexpected {other:?} between rows"))),
            }
        },
        other => return Err(Error::decode(format!("expected <data>, got {other:?}"))),
    }
    Ok(rows)
}

/// The element names the row grammar cares about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum N {
    MethodResponse,
    Params,
    Param,
    Fault,
    Value,
    Array,
    Data,
    Other,
}

impl N {
    fn of(name: &[u8]) -> N {
        match name {
            b"methodResponse" => N::MethodResponse,
            b"params" => N::Params,
            b"param" => N::Param,
            b"fault" => N::Fault,
            b"value" => N::Value,
            b"array" => N::Array,
            b"data" => N::Data,
            _ => N::Other,
        }
    }
}

#[derive(Debug)]
enum Tag {
    Start(N),
    End(N),
    Empty(N),
}

struct XmlRows<'a> {
    reader: Reader<&'a [u8]>,
    text: String,
}

fn xml_err(e: impl fmt::Display) -> Error {
    Error::decode(format!("xml: {e}"))
}

impl<'a> XmlRows<'a> {
    /// Next structural tag, skipping whitespace, declarations and comments.
    fn tag(&mut self) -> Result<Tag> {
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                Event::Start(e) => return Ok(Tag::Start(N::of(e.name().as_ref()))),
                Event::End(e) => return Ok(Tag::End(N::of(e.name().as_ref()))),
                Event::Empty(e) => return Ok(Tag::Empty(N::of(e.name().as_ref()))),
                Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => {}
                Event::Text(t) => {
                    return Err(Error::decode(format!(
                        "unexpected text {:?}",
                        String::from_utf8_lossy(&t)
                    )));
                }
                Event::Eof => return Err(Error::decode("unexpected end of document")),
                Event::GeneralRef(_) | Event::CData(_) => {
                    return Err(Error::decode("unexpected text between tags"));
                }
                _ => {}
            }
        }
    }

    fn start(&mut self, want: N) -> Result<()> {
        match self.tag()? {
            Tag::Start(t) if t == want => Ok(()),
            other => Err(Error::decode(format!(
                "expected start of {want:?}, got {other:?}"
            ))),
        }
    }

    fn end(&mut self, want: N) -> Result<()> {
        match self.tag()? {
            Tag::End(t) if t == want => Ok(()),
            other => Err(Error::decode(format!(
                "expected end of {want:?}, got {other:?}"
            ))),
        }
    }

    /// After a row's `<value>`: `<array><data>` cells `</data></array></value>`.
    fn row(&mut self, sink: &mut impl RowSink) -> Result<()> {
        self.start(N::Array)?;
        let mut col = 0;
        match self.tag()? {
            Tag::Empty(N::Data) => {}
            Tag::Start(N::Data) => loop {
                match self.tag()? {
                    Tag::Start(N::Value) => {
                        self.cell(col, sink)?;
                        col += 1;
                    }
                    Tag::End(N::Data) => break,
                    other => return Err(Error::decode(format!("unexpected {other:?} in a row"))),
                }
            },
            other => return Err(Error::decode(format!("expected <data>, got {other:?}"))),
        }
        self.end(N::Array)?;
        self.end(N::Value)?;
        sink.end_row(col)
    }

    /// After a cell's `<value>`, through `</value>`.
    fn cell(&mut self, col: usize, sink: &mut impl RowSink) -> Result<()> {
        self.text.clear();
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                Event::Text(t) => self.text.push_str(&t.decode().map_err(xml_err)?),
                Event::GeneralRef(r) => xmlrpc::push_ref(&mut self.text, &r)?,
                // `<value>text</value>`: an untyped string.
                Event::End(e) if e.name().as_ref() == b"value" => {
                    return sink.cell(col, Cell::Str(&self.text));
                }
                Event::Empty(e) => {
                    let cell = match e.name().as_ref() {
                        b"string" => Cell::Str(""),
                        other => {
                            return Err(Error::decode(format!(
                                "empty <{}/> cell",
                                String::from_utf8_lossy(other)
                            )));
                        }
                    };
                    sink.cell(col, cell)?;
                    return self.end(N::Value);
                }
                Event::Start(e) => {
                    let ty = e.name().into_inner();
                    self.text.clear();
                    self.scalar_text(ty)?;
                    let cell = match ty {
                        b"string" => Cell::Str(&self.text),
                        b"i8" | b"i4" | b"int" | b"ex:i8" => Cell::Int(
                            self.text
                                .trim()
                                .parse()
                                .map_err(|_| Error::decode(format!("bad int {:?}", self.text)))?,
                        ),
                        b"boolean" => Cell::Int(match self.text.trim() {
                            "1" => 1,
                            "0" => 0,
                            t => return Err(Error::decode(format!("bad boolean {t:?}"))),
                        }),
                        other => {
                            return Err(Error::decode(format!(
                                "unsupported cell type <{}>",
                                String::from_utf8_lossy(other)
                            )));
                        }
                    };
                    sink.cell(col, cell)?;
                    return self.end(N::Value);
                }
                Event::Eof => return Err(Error::decode("unterminated <value>")),
                _ => {}
            }
        }
    }

    /// Collect text until `</ty>` into `self.text`.
    fn scalar_text(&mut self, ty: &[u8]) -> Result<()> {
        loop {
            match self.reader.read_event().map_err(xml_err)? {
                Event::Text(t) => self.text.push_str(&t.decode().map_err(xml_err)?),
                Event::GeneralRef(r) => xmlrpc::push_ref(&mut self.text, &r)?,
                Event::CData(c) => self.text.push_str(&String::from_utf8_lossy(&c)),
                Event::End(e) if e.name().as_ref() == ty => return Ok(()),
                Event::Eof => return Err(Error::decode("unterminated scalar")),
                Event::Comment(_) => {}
                other => return Err(Error::decode(format!("unexpected {other:?} in a scalar"))),
            }
        }
    }
}

// ---------------------------------------------------------------- JSON

/// Decode `{"jsonrpc":"2.0","id":…,"result":[[…],…]}`.
pub fn decode_json(body: &[u8], sink: &mut impl RowSink) -> Result<usize> {
    let ctx = Ctx {
        sink: RefCell::new(sink),
        error: RefCell::new(None),
        rows: RefCell::new(0),
    };
    let mut de = serde_json::Deserializer::from_slice(body);
    let outcome = de.deserialize_map(ResponseVisitor { ctx: &ctx });
    if let Some(e) = ctx.error.into_inner() {
        return Err(e);
    }
    match outcome {
        Ok(Response::Rows) => {
            de.end().map_err(|e| Error::decode(format!("json: {e}")))?;
            Ok(ctx.rows.into_inner())
        }
        Ok(Response::Fault(code, message)) => Err(Error::Fault { code, message }),
        Ok(Response::Missing) => Err(Error::decode("response has neither result nor error")),
        Err(e) => Err(Error::decode(format!("json: {e}"))),
    }
}

struct Ctx<'s, S> {
    sink: RefCell<&'s mut S>,
    /// A sink error, kept typed while serde unwinds with a placeholder.
    error: RefCell<Option<Error>>,
    rows: RefCell<usize>,
}

impl<S: RowSink> Ctx<'_, S> {
    fn fail<E: de::Error>(&self, e: Error) -> E {
        let msg = e.to_string();
        self.error.borrow_mut().get_or_insert(e);
        E::custom(msg)
    }
}

enum Response {
    Rows,
    Fault(i64, String),
    Missing,
}

struct ResponseVisitor<'c, 's, S> {
    ctx: &'c Ctx<'s, S>,
}

impl<'de, S: RowSink> Visitor<'de> for ResponseVisitor<'_, '_, S> {
    type Value = Response;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON-RPC response object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Response, A::Error> {
        let mut out = Response::Missing;
        while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
            match key.as_ref() {
                "result" => {
                    map.next_value_seed(RowsSeed { ctx: self.ctx })?;
                    out = Response::Rows;
                }
                "error" => {
                    let err: serde_json::Value = map.next_value()?;
                    if !err.is_null() {
                        let code = err
                            .get("code")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(0);
                        let msg = err
                            .get("message")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("unknown error");
                        out = Response::Fault(code, msg.to_owned());
                    }
                }
                _ => {
                    map.next_value::<de::IgnoredAny>()?;
                }
            }
        }
        Ok(out)
    }
}

struct RowsSeed<'c, 's, S> {
    ctx: &'c Ctx<'s, S>,
}

impl<'de, S: RowSink> DeserializeSeed<'de> for RowsSeed<'_, '_, S> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de, S: RowSink> Visitor<'de> for RowsSeed<'_, '_, S> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an array of rows")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        while seq.next_element_seed(RowSeed { ctx: self.ctx })?.is_some() {
            *self.ctx.rows.borrow_mut() += 1;
        }
        Ok(())
    }
}

struct RowSeed<'c, 's, S> {
    ctx: &'c Ctx<'s, S>,
}

impl<'de, S: RowSink> DeserializeSeed<'de> for RowSeed<'_, '_, S> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de, S: RowSink> Visitor<'de> for RowSeed<'_, '_, S> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a row (array of scalars)")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        let mut col = 0;
        while seq
            .next_element_seed(CellSeed { ctx: self.ctx, col })?
            .is_some()
        {
            col += 1;
        }
        let r = self.ctx.sink.borrow_mut().end_row(col);
        r.map_err(|e| self.ctx.fail(e))
    }
}

struct CellSeed<'c, 's, S> {
    ctx: &'c Ctx<'s, S>,
    col: usize,
}

impl<'de, S: RowSink> DeserializeSeed<'de> for CellSeed<'_, '_, S> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<S: RowSink> CellSeed<'_, '_, S> {
    fn emit<E: de::Error>(&self, cell: Cell<'_>) -> std::result::Result<(), E> {
        let r = self.ctx.sink.borrow_mut().cell(self.col, cell);
        r.map_err(|e| self.ctx.fail(e))
    }
}

impl<'de, S: RowSink> Visitor<'de> for CellSeed<'_, '_, S> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an integer or string cell")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<(), E> {
        self.emit(Cell::Int(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<(), E> {
        let v = i64::try_from(v).map_err(|_| E::custom("integer out of range"))?;
        self.emit(Cell::Int(v))
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<(), E> {
        self.emit(Cell::Int(v as i64))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<(), E> {
        self.emit(Cell::Str(v))
    }
}

// ---------------------------------------------------------------- a general-purpose sink

/// Collects rows into a flat, owned table. Handy for tools and tests; hot paths should
/// implement [`RowSink`] directly.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Table {
    pub width: usize,
    pub cells: Vec<OwnedCell>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OwnedCell {
    Int(i64),
    Str(String),
}

impl Table {
    pub fn len(&self) -> usize {
        self.cells.len().checked_div(self.width).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn row(&self, i: usize) -> &[OwnedCell] {
        &self.cells[i * self.width..(i + 1) * self.width]
    }

    pub fn rows(&self) -> impl Iterator<Item = &[OwnedCell]> {
        self.cells.chunks(self.width.max(1))
    }
}

impl RowSink for Table {
    fn cell(&mut self, _col: usize, cell: Cell<'_>) -> Result<()> {
        self.cells.push(match cell {
            Cell::Int(i) => OwnedCell::Int(i),
            Cell::Str(s) => OwnedCell::Str(s.to_owned()),
        });
        Ok(())
    }

    fn end_row(&mut self, cols: usize) -> Result<()> {
        if self.width == 0 && !self.cells.is_empty() {
            self.width = cols;
        }
        if cols != self.width {
            return Err(Error::decode(format!(
                "ragged rows: {cols} cells, expected {}",
                self.width
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Value, jsonrpc};

    fn sample() -> Value {
        Value::Array(vec![
            Value::Array(vec![
                Value::from("AB"),
                Value::Int(1),
                Value::from("x & <y>"),
            ]),
            Value::Array(vec![
                Value::from(""),
                Value::Int(-7),
                Value::from("ünïcode"),
            ]),
        ])
    }

    fn expected() -> Table {
        Table {
            width: 3,
            cells: vec![
                OwnedCell::Str("AB".into()),
                OwnedCell::Int(1),
                OwnedCell::Str("x & <y>".into()),
                OwnedCell::Str("".into()),
                OwnedCell::Int(-7),
                OwnedCell::Str("ünïcode".into()),
            ],
        }
    }

    #[test]
    fn xml_matches_tree_decoder() {
        let body = xmlrpc::encode_response(&sample()).unwrap();
        let mut t = Table::default();
        assert_eq!(decode_xml(body.as_bytes(), &mut t).unwrap(), 2);
        assert_eq!(t, expected());
    }

    #[test]
    fn json_matches_tree_decoder() {
        let body = serde_json::to_vec(&jsonrpc::result_object(0.into(), &sample())).unwrap();
        let mut t = Table::default();
        assert_eq!(decode_json(&body, &mut t).unwrap(), 2);
        assert_eq!(t, expected());
    }

    #[test]
    fn empty_results() {
        let mut t = Table::default();
        assert_eq!(
            decode_xml(
                xmlrpc::encode_response(&Value::Array(vec![]))
                    .unwrap()
                    .as_bytes(),
                &mut t
            )
            .unwrap(),
            0
        );
        assert_eq!(
            decode_json(br#"{"jsonrpc":"2.0","id":0,"result":[]}"#, &mut t).unwrap(),
            0
        );
        assert!(t.is_empty());
    }

    #[test]
    fn faults() {
        let xml = xmlrpc::encode_fault(-500, "boom");
        assert!(matches!(
            decode_xml(xml.as_bytes(), &mut Table::default()),
            Err(Error::Fault { code: -500, .. })
        ));
        let json = br#"{"jsonrpc":"2.0","id":0,"error":{"code":-32602,"message":"bad"}}"#;
        assert!(matches!(
            decode_json(json, &mut Table::default()),
            Err(Error::Fault { code: -32602, .. })
        ));
    }

    #[test]
    fn sink_errors_propagate_typed() {
        struct Picky;
        impl RowSink for Picky {
            fn cell(&mut self, col: usize, cell: Cell<'_>) -> Result<()> {
                if col == 1 {
                    cell.str().map(|_| ())
                } else {
                    Ok(())
                }
            }
            fn end_row(&mut self, _: usize) -> Result<()> {
                Ok(())
            }
        }
        let body = serde_json::to_vec(&jsonrpc::result_object(0.into(), &sample())).unwrap();
        assert!(
            matches!(decode_json(&body, &mut Picky), Err(Error::Decode(m)) if m.contains("expected a string"))
        );
        let xml = xmlrpc::encode_response(&sample()).unwrap();
        assert!(matches!(
            decode_xml(xml.as_bytes(), &mut Picky),
            Err(Error::Decode(_))
        ));
    }

    #[test]
    fn rejects_malformed() {
        for bad in [&b""[..], b"<methodResponse>", b"<methodResponse><params><param><value><string>x</string></value></param></params></methodResponse>"] {
            assert!(decode_xml(bad, &mut Table::default()).is_err());
        }
        for bad in [
            &b""[..],
            b"[]",
            br#"{"result":[[1.5]]}"#,
            br#"{"result":[1]}"#,
            br#"{"result":[[]]} x"#,
        ] {
            assert!(
                decode_json(bad, &mut Table::default()).is_err(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }
}
