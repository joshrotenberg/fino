use mlua::{Lua, LuaString, Table, UserData, UserDataMethods};

use crate::{HttpError, InterruptHandle};

/// The most bytes a decoder takes at a time, and what the HTTP provider reads.
pub(crate) const CHUNK: usize = 16 * 1024;
const LIMIT: usize = 1024 * 1024;
const MAX_EXACT_INTEGER: u64 = (1 << 53) - 1;

#[derive(Default)]
struct Decoder {
    chunk: Vec<u8>,
    offset: usize,
    line: Vec<u8>,
    skip_lf: bool,
    saw_line: bool,
    data: String,
    event: String,
    pending_id: Option<String>,
    last_id: String,
    retry_ms: Option<u64>,
}

struct Event {
    event: String,
    data: String,
    id: String,
}

impl Decoder {
    fn next(&mut self) -> mlua::Result<Option<Event>> {
        InterruptHandle::check_active()?;
        while let Some(&byte) = self.chunk.get(self.offset) {
            self.offset += 1;
            if std::mem::take(&mut self.skip_lf) && byte == b'\n' {
                continue;
            }
            if matches!(byte, b'\r' | b'\n') {
                self.skip_lf = byte == b'\r';
                let event = self.finish_line()?;
                self.line.clear();
                if event.is_some() {
                    return Ok(event);
                }
            } else {
                if self.line.len() == LIMIT {
                    return Err(HttpError::lua("sse", "event-stream line exceeds 1 MiB"));
                }
                self.line.push(byte);
            }
        }
        self.chunk.clear();
        self.offset = 0;
        Ok(None)
    }

    fn finish_line(&mut self) -> mlua::Result<Option<Event>> {
        let text = String::from_utf8_lossy(&self.line);
        let line = if std::mem::replace(&mut self.saw_line, true) {
            text.as_ref()
        } else {
            text.strip_prefix('\u{feff}').unwrap_or(&text)
        };
        if line.is_empty() {
            if let Some(id) = self.pending_id.take() {
                self.last_id = id;
            }
            let event = std::mem::take(&mut self.event);
            if self.data.is_empty() {
                return Ok(None);
            }
            self.data.pop();
            return Ok(Some(Event {
                event: if event.is_empty() {
                    "message".to_owned()
                } else {
                    event
                },
                data: std::mem::take(&mut self.data),
                id: self.last_id.clone(),
            }));
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = value.to_owned(),
            "data" => {
                if self.data.len() + value.len() + 1 > LIMIT {
                    return Err(HttpError::lua("sse", "event-stream data exceeds 1 MiB"));
                }
                self.data.push_str(value);
                self.data.push('\n');
            }
            "id" if !value.contains('\0') => self.pending_id = Some(value.to_owned()),
            "retry" if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) => {
                if let Ok(retry) = value.parse::<u64>()
                    && retry <= MAX_EXACT_INTEGER
                {
                    self.retry_ms = Some(retry);
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

impl UserData for Decoder {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("push", |_, decoder, chunk: LuaString| {
            let bytes = chunk.as_bytes();
            if !decoder.chunk.is_empty() || bytes.len() > CHUNK {
                return Err(HttpError::lua(
                    "sse",
                    "expected one HTTP chunk after draining the previous chunk",
                ));
            }
            decoder.chunk.extend_from_slice(&bytes);
            Ok(())
        });
        methods.add_method_mut("next", |lua, decoder, ()| {
            let Some(event) = decoder.next()? else {
                return Ok(None);
            };
            let result = lua.create_table()?;
            result.raw_set("event", event.event)?;
            result.raw_set("data", event.data)?;
            result.raw_set("id", event.id)?;
            result.set_readonly(true);
            Ok(Some(result))
        });
        methods.add_method("last_event_id", |_, decoder, ()| {
            Ok(decoder.last_id.clone())
        });
        // The protocol sends milliseconds. A script takes seconds, as every wait does.
        methods.add_method("retry", |_, decoder, ()| {
            Ok(decoder.retry_ms.map(|millis| millis as f64 / 1000.0))
        });
        methods.add_method_mut("discard", |_, decoder, ()| {
            *decoder = Self {
                last_id: std::mem::take(&mut decoder.last_id),
                retry_ms: decoder.retry_ms,
                ..Self::default()
            };
            Ok(())
        });
    }
}

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set(
        "new",
        lua.create_function(|lua, ()| lua.create_userdata(Decoder::default()))?,
    )?;
    exports.set_readonly(true);
    Ok(exports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bom_newlines_and_utf8_work_when_every_byte_arrives_separately() -> mlua::Result<()> {
        let mut decoder = Decoder::default();
        let mut events = Vec::new();
        let data = b"\xef\xbb\xbfevent: info\r\nid: a\nretry: 0\rdata: \xce\xbb\r\n\r\ndata:\n\n";
        for byte in data {
            decoder.chunk.push(*byte);
            while let Some(event) = decoder.next()? {
                events.push((event.event, event.data, event.id));
            }
        }
        assert_eq!(
            events,
            [
                ("info".into(), "λ".into(), "a".into()),
                ("message".into(), "".into(), "a".into()),
            ]
        );
        assert_eq!(decoder.retry_ms, Some(0));
        Ok(())
    }

    #[test]
    fn a_large_line_or_assembled_payload_fails_before_growing_past_the_limit() -> mlua::Result<()> {
        for (record, expected) in [(b'a', "line exceeds"), (b'\n', "data exceeds")] {
            let mut decoder = Decoder::default();
            let mut chunk = vec![record; CHUNK];
            if record == b'\n' {
                chunk[..5].copy_from_slice(b"data:");
                chunk[5..CHUNK - 1].fill(b'a');
            }
            for _ in 0..LIMIT / CHUNK {
                decoder.chunk.extend_from_slice(&chunk);
                assert!(decoder.next()?.is_none());
            }
            decoder.chunk.extend_from_slice(&chunk);
            let error = decoder.next().err().expect("size limit");
            assert_eq!(error.downcast_ref::<HttpError>().unwrap().kind, "sse");
            assert!(error.to_string().contains(expected), "{error}");
        }
        Ok(())
    }
}
