//! Bounded gzip compression and multi-member decompression over Luau byte strings.
use std::io::{self, BufRead, Read, Write};

use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use mlua::{Error, Lua, LuaString, Table, Value};

use crate::InterruptHandle;

const MAX_RAW_BYTES: usize = 4 * 1024 * 1024;
const MAX_GZIP_BYTES: usize = 5 * 1024 * 1024;
const CHUNK: usize = 16 * 1024;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("compress", lua.create_function(compress)?)?;
    exports.raw_set("decompress", lua.create_function(decompress)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn compress(lua: &Lua, value: Value) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = value else {
        return Err(Error::runtime("gzip.compress expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_RAW_BYTES {
        return Err(Error::runtime("gzip.compress: input exceeds 4 MiB"));
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    for chunk in bytes.chunks(CHUNK) {
        InterruptHandle::check_active()?;
        encoder.write_all(chunk)?;
    }
    let gzip = encoder.finish()?;
    InterruptHandle::check_active()?;
    if gzip.len() > MAX_GZIP_BYTES {
        return Err(Error::runtime("gzip.compress: output exceeds 5 MiB"));
    }
    lua.create_string(gzip)
}

fn decompress(lua: &Lua, value: Value) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = value else {
        return Err(Error::runtime("gzip.decompress expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_GZIP_BYTES {
        return Err(Error::runtime("gzip.decompress: input exceeds 5 MiB"));
    }
    // flate2 reads the entire 10-byte fixed header before checking the magic.
    if bytes.len() < 10 && !matches!(bytes.as_ref(), [] | [0x1f] | [0x1f, 0x8b, ..]) {
        InterruptHandle::check_active()?;
        return Err(Error::runtime("gzip.decompress: invalid gzip header"));
    }
    lua.create_string(decode(bytes.as_ref())?)
}

// A gzip reader can consume input without yielding any output. Poll on input
// refills as well as output chunks, including while it reads member headers.
struct CheckedInput<R>(R);

impl<R: Read> Read for CheckedInput<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        InterruptHandle::check_active().map_err(|_| io::Error::other("gzip input interrupted"))?;
        let len = buf.len().min(CHUNK);
        self.0.read(&mut buf[..len])
    }
}

impl<R: BufRead> BufRead for CheckedInput<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        InterruptHandle::check_active().map_err(|_| io::Error::other("gzip input interrupted"))?;
        let bytes = self.0.fill_buf()?;
        Ok(&bytes[..bytes.len().min(CHUNK)])
    }

    fn consume(&mut self, amount: usize) {
        self.0.consume(amount);
    }
}

fn read_chunk(decoder: &mut impl Read, chunk: &mut [u8]) -> mlua::Result<usize> {
    let read = decoder.read(chunk);
    // Keep typed cancellation and deadline errors ahead of codec or input errors.
    InterruptHandle::check_active()?;
    read.map_err(|error| Error::runtime(format!("gzip.decompress: {error}")))
}

fn decode(input: &[u8]) -> mlua::Result<Vec<u8>> {
    let mut decoder = GzDecoder::new(CheckedInput(input));
    let mut raw = Vec::new();
    let mut chunk = [0; CHUNK];
    loop {
        let n = read_chunk(&mut decoder, &mut chunk)?;
        if n == 0 {
            // The single-member decoder verifies the trailer before returning
            // EOF. Its reader then starts at the first byte after that member.
            let remaining = decoder.get_ref().0;
            match remaining {
                [] => return Ok(raw),
                [0x1f] | [0x1f, 0x8b, ..] => {
                    decoder.reset(CheckedInput(remaining));
                    continue;
                }
                _ => {
                    return Err(Error::runtime(
                        "gzip.decompress: trailing data after gzip stream",
                    ));
                }
            }
        }
        if n > MAX_RAW_BYTES - raw.len() {
            return Err(Error::runtime("gzip.decompress: output exceeds 4 MiB"));
        }
        raw.extend_from_slice(&chunk[..n]);
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::*;
    use crate::Interrupted;

    struct InterruptAfterByte<'a> {
        member: &'a [u8],
        interrupt: &'a InterruptHandle,
        reads: usize,
    }

    impl Read for InterruptAfterByte<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(1);
            let n = self.member.read(&mut buf[..len])?;
            self.reads += 1;
            assert!(self.interrupt.request());
            Ok(n)
        }
    }

    #[test]
    fn input_refills_can_interrupt_before_the_first_output_byte() {
        let member = GzEncoder::new(Vec::new(), Compression::default())
            .finish()
            .unwrap();
        let interrupt = InterruptHandle::default();
        let mut input = InterruptAfterByte {
            member: &member,
            interrupt: &interrupt,
            reads: 0,
        };
        let error = interrupt
            .run(|| {
                let mut decoder = GzDecoder::new(CheckedInput(BufReader::new(&mut input)));
                read_chunk(&mut decoder, &mut [0; CHUNK])
            })
            .unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        assert_eq!(
            input.reads, 1,
            "the next header refill must observe cancellation"
        );
    }
}
