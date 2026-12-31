//! JSON text straight onto the Luau stack, with no intermediate tree.
//!
//! This parser only answers for documents it fully accepts. On anything else
//! it declines, and the caller asks the reference parser, which owns every
//! error message. It therefore has to be at least as strict as `serde_json`
//! and must build exactly the tables the reference path builds: the same
//! capacities, the same insertion order and the same array marks.
//!
//! A document that fails near its end would cost the reference parser the
//! whole text again. When this parser declines at something it takes for a
//! syntax error, it says where the reference parser would stand at the last
//! separator before that: see [`Resume`].
use std::{ffi::c_void, os::raw::c_int};

use mlua::{Error, Lua, Value, ffi};

use super::{MAX_DEPTH, MAX_SAFE_INTEGER, marks};
use crate::InterruptHandle;

/// Stack slots one container may hold before it moves them into a table.
/// Even, so that an object never separates a key from its value.
const BUFFERED: c_int = 256;
/// Values decoded between two cancellation checks.
const CHECK_INTERVAL: u32 = 4096;

const QUOTE: u8 = 1;
const ESCAPE: u8 = 2;
const CONTROL: u8 = 3;

/// Bytes that end the plain run of a string.
static STRING_STOP: [u8; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 0x20 {
        table[byte] = CONTROL;
        byte += 1;
    }
    table[b'"' as usize] = QUOTE;
    table[b'\\' as usize] = ESCAPE;
    table
};

/// Powers of ten that an `f64` represents exactly.
static EXACT_POWERS: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// Powers of ten that fit in a `u64`.
static POWERS: [u64; 20] = {
    let mut table = [1; 20];
    let mut index = 1;
    while index < 20 {
        table[index] = table[index - 1] * 10;
        index += 1;
    }
    table
};

/// `1 / 10^n` for the powers in `POWERS`, as the 64 bits below the point of
/// a number from a half to one, rounded down, and the power of two to divide
/// by for the rest. The first entry is not used.
static RECIPROCALS: [(u64, u32); 20] = {
    let mut table = [(0, 0); 20];
    let mut index = 1;
    while index < 20 {
        let shift = 63 + (64 - POWERS[index].leading_zeros());
        table[index] = (((1u128 << shift) / POWERS[index] as u128) as u64, shift);
        index += 1;
    }
    table
};

struct Frame {
    object: bool,
    /// A table below the buffered slots already holds `stored` earlier slots.
    spilled: bool,
    buffered: c_int,
    stored: c_int,
    /// Where this object's key identities start in `Decoder::keys`.
    keys: usize,
}

/// What the reference parser expects at [`Decoder::resume_at`]. Everything
/// before that offset is accepted, and `Decoder::frames` are the containers
/// open there.
#[derive(Clone, Copy)]
enum Expect {
    /// The document's value. Nothing has been read.
    Document,
    /// The first element after an array's `[`, or its `]`.
    FirstElement,
    /// The element after an array's `,`.
    Element,
    /// The first key after an object's `{`, or its `}`.
    FirstKey,
    /// The key after an object's `,`.
    Key,
    /// The value after a key's `:`.
    Field,
    /// What follows a complete value: a separator, the innermost container's
    /// end, or the end of the document.
    Separator,
}

/// Where the reference parser can take over from a declined pass, and a text
/// that puts it in the state it would have there.
///
/// `serde_json` keeps three things as it parses: the containers it is inside,
/// whether the innermost has had an element, and its distance from the
/// recursion limit. `opening` holds as many containers, in the same order,
/// with empty strings in place of what they held. It has no line feed.
pub(super) struct Resume {
    /// JSON to parse in place of the text before `at`.
    pub opening: String,
    /// Offset in the document of the first byte that still has to be parsed.
    pub at: usize,
}

pub(super) enum Outcome {
    Decoded(Value),
    /// The reference path decides. It may start from the resume point when
    /// there is one, as long as it then finds an error.
    Declined(Option<Resume>),
}

struct Decoder<'a> {
    text: &'a [u8],
    at: usize,
    /// See [`Expect`].
    resume_at: usize,
    expect: Expect,
    /// The pass declined at something that may be valid JSON.
    unsupported: bool,
    frames: Vec<Frame>,
    /// Interned key strings of every open object, for duplicate detection.
    keys: Vec<*const c_void>,
    unescaped: Vec<u8>,
    /// The deepest nesting the Luau stack has room for.
    reserved: usize,
    until_check: u32,
    interrupted: Option<Error>,
}

/// Decode `text`, which the caller has validated as UTF-8 within the size
/// limit.
pub(super) fn decode(lua: &Lua, text: &[u8]) -> mlua::Result<Outcome> {
    let mut decoder = Decoder {
        text,
        at: 0,
        resume_at: 0,
        expect: Expect::Document,
        unsupported: false,
        frames: Vec::new(),
        keys: Vec::new(),
        unescaped: Vec::new(),
        reserved: 0,
        until_check: CHECK_INTERVAL,
        interrupted: None,
    };
    let mut accepted = false;
    // SAFETY: exec_raw locks this VM and runs the closure in a protected call
    // that starts with an empty stack. The closure owns nothing that
    // needs dropping: all buffers live in `decoder`, outside the call, so an
    // allocation error raised by Luau cannot leak or double-free them. Every
    // index used below addresses a slot this function pushed after reserving
    // room with `lua_checkstack`.
    let value: Value = unsafe {
        lua.exec_raw((), |state| {
            accepted = decoder.document(state);
            if !accepted {
                ffi::lua_settop(state, 0);
            }
        })
    }?;
    if let Some(error) = decoder.interrupted {
        return Err(error);
    }
    Ok(if accepted {
        Outcome::Decoded(value)
    } else {
        Outcome::Declined(decoder.resume())
    })
}

impl Decoder<'_> {
    /// Note what the reference parser expects at the cursor.
    #[inline]
    fn expect(&mut self, expect: Expect) {
        self.resume_at = self.at;
        self.expect = expect;
    }

    /// Decline at something that the reference parser may accept.
    #[cold]
    fn unsupported<T>(&mut self) -> Option<T> {
        self.unsupported = true;
        None
    }

    /// Where the reference parser can take over, if that saves it anything.
    fn resume(&self) -> Option<Resume> {
        if self.unsupported || self.interrupted.is_some() {
            return None;
        }
        let (outer, innermost) = match self.expect {
            Expect::Document => return None,
            Expect::Separator => match self.frames.split_last() {
                None => (&self.frames[..], "\"\""),
                Some((frame, outer)) if frame.object => (outer, "{\"\":\"\""),
                Some((_, outer)) => (outer, "[\"\""),
            },
            expect => {
                let (_, outer) = self.frames.split_last()?;
                let innermost = match expect {
                    Expect::FirstElement => "[",
                    Expect::Element => "[\"\",",
                    Expect::FirstKey => "{",
                    Expect::Key => "{\"\":\"\",",
                    _ => "{\"\":",
                };
                (outer, innermost)
            }
        };
        let mut opening = String::with_capacity(4 * outer.len() + innermost.len());
        for frame in outer {
            opening.push_str(if frame.object { "{\"\":" } else { "[" });
        }
        opening.push_str(innermost);
        Some(Resume {
            opening,
            at: self.resume_at,
        })
    }

    /// Leaves the decoded document in slot 1 when it returns true.
    unsafe fn document(&mut self, state: *mut ffi::lua_State) -> bool {
        // SAFETY: see `decode`. Each container reserves its buffer in `open`.
        unsafe {
            if ffi::lua_checkstack(state, 8) == 0 {
                self.unsupported = true;
                return false;
            }
            'value: loop {
                match self.skip_whitespace() {
                    b'"' => {
                        self.at += 1;
                        if !self.string(state) {
                            return false;
                        }
                    }
                    b'{' => {
                        self.at += 1;
                        if !self.open(state, true) {
                            return false;
                        }
                        self.expect(Expect::FirstKey);
                        if self.skip_whitespace() != b'}' {
                            if !self.key(state) {
                                return false;
                            }
                            continue 'value;
                        }
                        self.at += 1;
                        self.frames.pop();
                        ffi::lua_createtable(state, 0, 0);
                    }
                    b'[' => {
                        self.at += 1;
                        if !self.open(state, false) {
                            return false;
                        }
                        self.expect(Expect::FirstElement);
                        if self.skip_whitespace() != b']' {
                            continue 'value;
                        }
                        self.at += 1;
                        self.close_array(state);
                    }
                    b'-' | b'0'..=b'9' => match self.number() {
                        Some(number) => ffi::lua_pushnumber(state, number),
                        None => return false,
                    },
                    b't' if self.literal(b"true") => ffi::lua_pushboolean(state, 1),
                    b'f' if self.literal(b"false") => ffi::lua_pushboolean(state, 0),
                    b'n' if self.literal(b"null") => {
                        ffi::lua_pushlightuserdata(state, std::ptr::null_mut());
                    }
                    _ => return false,
                }

                // The value on top of the stack now belongs to its container.
                loop {
                    self.expect(Expect::Separator);
                    self.until_check -= 1;
                    if self.until_check == 0 {
                        self.until_check = CHECK_INTERVAL;
                        if let Err(error) = InterruptHandle::check_active() {
                            self.interrupted = Some(error);
                            return false;
                        }
                    }
                    let Some(frame) = self.frames.last_mut() else {
                        break 'value;
                    };
                    frame.buffered += 1;
                    let object = frame.object;
                    if frame.buffered == BUFFERED {
                        spill(state, frame);
                    }
                    match self.skip_whitespace() {
                        b',' => {
                            self.at += 1;
                            self.expect(if object { Expect::Key } else { Expect::Element });
                            if object && !self.key(state) {
                                return false;
                            }
                            continue 'value;
                        }
                        b']' if !object => {
                            self.at += 1;
                            self.close_array(state);
                        }
                        b'}' if object => {
                            self.at += 1;
                            if !self.close_object(state) {
                                self.unsupported = true;
                                return false;
                            }
                        }
                        _ => return false,
                    }
                }
            }
            self.skip_whitespace();
            self.at == self.text.len()
        }
    }

    /// The next byte that is not JSON whitespace, or NUL at the end.
    #[inline]
    fn skip_whitespace(&mut self) -> u8 {
        loop {
            match self.text.get(self.at) {
                Some(b' ' | b'\n' | b'\r' | b'\t') => self.at += 1,
                Some(&byte) => return byte,
                None => return 0,
            }
        }
    }

    #[inline]
    fn literal(&mut self, word: &[u8]) -> bool {
        let matched = self.text[self.at..].starts_with(word);
        if matched {
            self.at += word.len();
        }
        matched
    }

    unsafe fn open(&mut self, state: *mut ffi::lua_State, object: bool) -> bool {
        // serde_json accepts 127 nested containers and rejects the next one.
        if self.frames.len() >= MAX_DEPTH {
            return false;
        }
        if self.frames.len() == self.reserved {
            // Every level buffers at most BUFFERED slots above one table.
            self.reserved += 1;
            let slots = self.reserved as c_int * (BUFFERED + 1) + 8;
            // SAFETY: see `decode`.
            if unsafe { ffi::lua_checkstack(state, slots - ffi::lua_gettop(state)) } == 0 {
                self.unsupported = true;
                return false;
            }
        }
        self.frames.push(Frame {
            object,
            spilled: false,
            buffered: 0,
            stored: 0,
            keys: self.keys.len(),
        });
        true
    }

    /// Push the object key at the cursor and consume its colon.
    unsafe fn key(&mut self, state: *mut ffi::lua_State) -> bool {
        if self.skip_whitespace() != b'"' {
            return false;
        }
        self.at += 1;
        // SAFETY: see `decode`. The pushed string stays on the stack or in
        // the spill table until its object closes, so its address is stable.
        unsafe {
            if !self.string(state) {
                return false;
            }
            self.keys.push(ffi::lua_topointer(state, -1));
        }
        if let Some(frame) = self.frames.last_mut() {
            frame.buffered += 1;
        }
        if self.skip_whitespace() != b':' {
            return false;
        }
        self.at += 1;
        self.expect(Expect::Field);
        true
    }

    /// Push the string whose opening quote was just consumed.
    unsafe fn string(&mut self, state: *mut ffi::lua_State) -> bool {
        let text = self.text;
        let start = self.at;
        let mut at = start;
        let stop = loop {
            let Some(&byte) = text.get(at) else {
                return false;
            };
            let stop = STRING_STOP[byte as usize];
            if stop != 0 {
                break stop;
            }
            at += 1;
        };
        if stop == QUOTE {
            self.at = at + 1;
            // SAFETY: see `decode`. Luau copies the bytes.
            unsafe { ffi::lua_pushlstring_(state, text[start..at].as_ptr().cast(), at - start) };
            return true;
        }

        self.unescaped.clear();
        self.unescaped.extend_from_slice(&text[start..at]);
        loop {
            let Some(&byte) = text.get(at) else {
                return false;
            };
            match STRING_STOP[byte as usize] {
                QUOTE => break,
                ESCAPE => {
                    let Some(next) = self.escape(at + 1) else {
                        return false;
                    };
                    at = next;
                }
                CONTROL => return false,
                _ => {
                    let run = at;
                    while text
                        .get(at)
                        .is_some_and(|&byte| STRING_STOP[byte as usize] == 0)
                    {
                        at += 1;
                    }
                    self.unescaped.extend_from_slice(&text[run..at]);
                }
            }
        }
        self.at = at + 1;
        // SAFETY: see `decode`. Luau copies the bytes.
        unsafe {
            ffi::lua_pushlstring_(state, self.unescaped.as_ptr().cast(), self.unescaped.len());
        }
        true
    }

    /// Append the escape whose backslash precedes `at`; return what follows.
    fn escape(&mut self, at: usize) -> Option<usize> {
        let byte = match *self.text.get(at)? {
            b'"' => b'"',
            b'\\' => b'\\',
            b'/' => b'/',
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let first = self.hex(at + 1)?;
                let (scalar, next) = match first {
                    0xDC00..=0xDFFF => return None,
                    0xD800..=0xDBFF => {
                        if self.text.get(at + 5..at + 7)? != b"\\u" {
                            return None;
                        }
                        let second = self.hex(at + 7)?;
                        if !(0xDC00..=0xDFFF).contains(&second) {
                            return None;
                        }
                        (
                            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00),
                            at + 11,
                        )
                    }
                    _ => (first, at + 5),
                };
                let mut utf8 = [0; 4];
                let encoded = char::from_u32(scalar)?.encode_utf8(&mut utf8);
                self.unescaped.extend_from_slice(encoded.as_bytes());
                return Some(next);
            }
            _ => return None,
        };
        self.unescaped.push(byte);
        Some(at + 1)
    }

    fn hex(&self, at: usize) -> Option<u32> {
        let digits = self.text.get(at..at + 4)?;
        let mut value = 0;
        for &digit in digits {
            value = value << 4 | char::from(digit).to_digit(16)?;
        }
        Some(value)
    }

    /// Parse the number at the cursor with the reference path's results:
    /// correctly rounded, finite, and exact when it is written as an integer.
    fn number(&mut self) -> Option<f64> {
        let text = self.text;
        let mut at = self.at;
        let negative = text[at] == b'-';
        if negative {
            at += 1;
        }
        let digits_start = at;
        let mut mantissa: u64 = 0;
        match text.get(at) {
            Some(b'0') => {
                at += 1;
                if text.get(at).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
            }
            Some(b'1'..=b'9') => at = digits(text, at, &mut mantissa),
            _ => return None,
        }
        let mut count = at - digits_start;
        let mut exponent: i32 = 0;
        let mut integer = true;
        if text.get(at) == Some(&b'.') {
            integer = false;
            let fraction_start = at + 1;
            at = digits(text, fraction_start, &mut mantissa);
            let fraction = at - fraction_start;
            if fraction == 0 {
                return None;
            }
            count += fraction;
            // More digits than this take the slow path, which ignores it.
            exponent = -(fraction.min(64) as i32);
        }
        if let Some(b'e' | b'E') = text.get(at) {
            integer = false;
            at += 1;
            let negative_exponent = match text.get(at) {
                Some(b'+') => {
                    at += 1;
                    false
                }
                Some(b'-') => {
                    at += 1;
                    true
                }
                _ => false,
            };
            let exponent_start = at;
            let mut explicit: i32 = 0;
            while let Some(digit) = text.get(at).filter(|byte| byte.is_ascii_digit()) {
                // Leave exponents this unusual to the reference path.
                if at - exponent_start == 3 {
                    return self.unsupported();
                }
                explicit = explicit * 10 + i32::from(digit - b'0');
                at += 1;
            }
            if at == exponent_start {
                return None;
            }
            exponent += if negative_exponent {
                -explicit
            } else {
                explicit
            };
        }
        self.at = at;

        // Nineteen digits fit in a u64, so `mantissa` is exact up to there.
        let magnitude = if integer {
            // An integer with more digits is out of range in any case, and
            // the reference path has the error.
            if count > 19 || mantissa > MAX_SAFE_INTEGER as u64 {
                return self.unsupported();
            }
            mantissa as f64
        } else if count <= 19 && mantissa <= 1 << 53 && (-22..=22).contains(&exponent) {
            // Both operands are exact, so one operation rounds correctly.
            if exponent < 0 {
                mantissa as f64 / EXACT_POWERS[-exponent as usize]
            } else {
                mantissa as f64 * EXACT_POWERS[exponent as usize]
            }
        } else if count <= 19 && (-18..0).contains(&exponent) {
            // Here the mantissa exceeds 2^53, so this quotient has at least
            // 57 bits. Its lowest bit can then record a remainder without
            // disturbing the bits that decide the rounding.
            quotient(mantissa, -exponent as usize).unwrap_or_else(|| {
                let divisor = u128::from(POWERS[-exponent as usize]);
                let scaled = u128::from(mantissa) << 64;
                let quotient = scaled / divisor;
                let inexact = u128::from(quotient * divisor != scaled);
                (quotient | inexact) as f64 * (1.0 / 18_446_744_073_709_551_616.0)
            })
        } else {
            if count > 64 {
                return self.unsupported();
            }
            // SAFETY: the token is ASCII digits, signs, a point and an `e`.
            let token = unsafe { std::str::from_utf8_unchecked(&text[digits_start..at]) };
            let Some(parsed) = token
                .parse::<f64>()
                .ok()
                .filter(|parsed| parsed.is_finite())
            else {
                return self.unsupported();
            };
            parsed
        };
        Some(if negative { -magnitude } else { magnitude })
    }

    /// Replace the array's buffered elements with its table, sized exactly.
    unsafe fn close_array(&mut self, state: *mut ffi::lua_State) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        // SAFETY: see `decode`. The frame's slots are the top of the stack.
        unsafe {
            if frame.spilled {
                flush(state, &frame);
                let length = frame.stored + frame.buffered;
                ffi::lua_createtable(state, length, 0);
                for index in 1..=length {
                    ffi::lua_rawgeti_(state, -2, index);
                    ffi::lua_rawseti_(state, -2, index);
                }
                ffi::lua_replace(state, -2);
                // Remember the shape, so that an emptied array still encodes
                // as [].
                marks::mark(state, -1);
            } else {
                marks::collect(state, frame.buffered);
            }
        }
    }

    /// Replace the object's buffered pairs with its table. Fields are
    /// inserted in document order into a table sized for exactly that many.
    unsafe fn close_object(&mut self, state: *mut ffi::lua_State) -> bool {
        let Some(frame) = self.frames.pop() else {
            return false;
        };
        let keys = &mut self.keys[frame.keys..];
        let pairs = keys.len() as c_int;
        // A repeated key keeps its first position and takes the last value.
        // That is rare enough to leave to the reference path.
        let repeated = if keys.len() <= 32 {
            (1..keys.len()).any(|index| keys[..index].contains(&keys[index]))
        } else {
            keys.sort_unstable();
            keys.windows(2).any(|pair| pair[0] == pair[1])
        };
        self.keys.truncate(frame.keys);
        if repeated {
            return false;
        }
        // SAFETY: see `decode`. The frame's slots are the top of the stack.
        unsafe {
            if frame.spilled {
                flush(state, &frame);
                ffi::lua_createtable(state, 0, pairs);
                for pair in 0..pairs {
                    ffi::lua_rawgeti_(state, -2, 2 * pair + 1);
                    ffi::lua_rawgeti_(state, -3, 2 * pair + 2);
                    ffi::lua_rawset(state, -3);
                }
                ffi::lua_replace(state, -2);
            } else {
                ffi::lua_createtable(state, 0, pairs);
                let table = ffi::lua_gettop(state);
                let first = table - 2 * pairs;
                for pair in 0..pairs {
                    ffi::lua_pushvalue(state, first + 2 * pair);
                    ffi::lua_pushvalue(state, first + 2 * pair + 1);
                    ffi::lua_rawset(state, table);
                }
                ffi::lua_replace(state, first);
                ffi::lua_settop(state, first);
            }
        }
        true
    }
}

/// Fold the run of ASCII digits at `at` into `mantissa`, which wraps once it
/// has taken more than nineteen digits, and return where the run ends.
#[inline]
fn digits(text: &[u8], mut at: usize, mantissa: &mut u64) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    // Eight digits at a time: the first digit is the lowest byte.
    while let Some(chunk) = text.get(at..at + 8) {
        let mut word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]) ^ (ONES * 0x30);
        // A byte above nine sets its high bit here. A carry can only spoil
        // bytes after the first such byte, which are not read.
        let other = (word.wrapping_add(ONES * 0x76) | word) & (ONES * 0x80);
        let run = if other == 0 {
            8
        } else {
            other.trailing_zeros() as usize / 8
        };
        if run == 0 {
            return at;
        }
        // Shift the run to the top, so that what is missing reads as zeros.
        word <<= 8 * (8 - run);
        // Then combine neighbours: digits to pairs, pairs to fours, to eight.
        word = (word.wrapping_mul((10 << 8) + 1) >> 8) & 0x00ff_00ff_00ff_00ff;
        word = (word.wrapping_mul((100 << 16) + 1) >> 16) & 0x0000_ffff_0000_ffff;
        word = word.wrapping_mul((10_000 << 32) + 1) >> 32;
        *mantissa = mantissa.wrapping_mul(POWERS[run]).wrapping_add(word);
        at += run;
        if run < 8 {
            return at;
        }
    }
    while let Some(digit) = text.get(at).filter(|byte| byte.is_ascii_digit()) {
        *mantissa = mantissa
            .wrapping_mul(10)
            .wrapping_add(u64::from(digit - b'0'));
        at += 1;
    }
    at
}

/// `mantissa / 10^power`, correctly rounded, for a mantissa above zero and a
/// power from 1 to 18. `None` when 64 bits of the quotient do not settle the
/// rounding, which is about once in a hundred.
#[inline]
pub(super) fn quotient(mantissa: u64, power: usize) -> Option<f64> {
    let (reciprocal, shift) = RECIPROCALS[power];
    let zeros = mantissa.leading_zeros();
    // Both factors are at least 2^63, and the reciprocal is less than one too
    // small. The quotient, scaled by a power of two, is therefore at least
    // `high`, at least 2^62 and less than `high + 2`.
    let product = u128::from(mantissa << zeros) * u128::from(reciprocal);
    let high = (product >> 64) as u64;
    // An `f64` keeps 53 of these 63 or 64 bits. Every point where its rounding
    // changes is a multiple of 2^9, and none lies in that range.
    if !(1..=509).contains(&(high & 511)) {
        return None;
    }
    // The product with a power of two is exact.
    let scale = f64::from_bits(u64::from(1023 + 64 - shift - zeros) << 52);
    Some(high as f64 * scale)
}

/// Move a full buffer into the frame's spill table, creating it first.
unsafe fn spill(state: *mut ffi::lua_State, frame: &mut Frame) {
    // SAFETY: see `decode`. The frame's slots are the top of the stack.
    unsafe {
        if !frame.spilled {
            ffi::lua_createtable(state, 2 * BUFFERED, 0);
            ffi::lua_insert(state, -(frame.buffered + 1));
            frame.spilled = true;
        }
        flush(state, frame);
    }
    frame.stored += frame.buffered;
    frame.buffered = 0;
}

/// Pop the buffered slots into the table directly below them.
unsafe fn flush(state: *mut ffi::lua_State, frame: &Frame) {
    for slot in (1..=frame.buffered).rev() {
        // SAFETY: see `decode`. Each store pops the slot it just wrote.
        unsafe { ffi::lua_rawseti_(state, -(slot + 1), frame.stored + slot) };
    }
}
