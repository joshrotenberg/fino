//! A limit on how many tokens the YAML scanner reads before it returns one.
//!
//! The scanner keeps every token of a flow collection that may still turn out
//! to be a mapping key. It has no limit of its own and does not show how much
//! it holds, so this input counts the tokens it starts.
use std::cell::Cell;

use saphyr_parser::{Input, StrInput, input::SkipTabs};

/// Enough for a list of a million scalars, each with its comma.
const MAX_TOKENS: usize = 2_000_000;

/// The tokens read since the parser last returned an event.
#[derive(Default)]
pub(super) struct ReadAhead(Cell<usize>);

impl ReadAhead {
    pub(super) fn exceeded(&self) -> bool {
        self.0.get() > MAX_TOKENS
    }

    pub(super) fn reset(&self) {
        self.0.set(0);
    }
}

pub(super) struct LimitedInput<'input> {
    text: StrInput<'input>,
    tokens: &'input ReadAhead,
    /// The scanner asks for four characters before each token.
    at_token: Cell<bool>,
}

impl<'input> LimitedInput<'input> {
    pub(super) fn new(text: &'input str, tokens: &'input ReadAhead) -> Self {
        Self {
            text: StrInput::new(text),
            tokens,
            at_token: Cell::new(false),
        }
    }
}

macro_rules! forward {
    ($(fn $name:ident(&mut self $(, $arg:ident: $ty:ty)?) $(-> $result:ty)?;)*) => {
        $(
            #[inline]
            fn $name(&mut self $(, $arg: $ty)?) $(-> $result)? {
                self.text.$name($($arg)?)
            }
        )*
    };
    ($(fn $name:ident(&self $(, $arg:ident: $ty:ty)?) -> $result:ty;)*) => {
        $(
            #[inline]
            fn $name(&self $(, $arg: $ty)?) -> $result {
                self.text.$name($($arg)?)
            }
        )*
    };
}

impl Input for LimitedInput<'_> {
    #[inline]
    fn lookahead(&mut self, count: usize) {
        self.at_token.set(count == 4);
        self.text.lookahead(count);
    }

    /// The scanner asks this once at the start of each token, and stops when it
    /// is true. It also asks at each line of a quoted scalar.
    #[inline]
    fn next_is_z(&self) -> bool {
        if self.at_token.take() {
            self.tokens.0.set(self.tokens.0.get() + 1);
        }
        self.tokens.exceeded() || self.text.next_is_z()
    }

    forward! {
        fn raw_read_ch(&mut self) -> char;
        fn raw_read_non_breakz_ch(&mut self) -> Option<char>;
        fn skip(&mut self);
        fn skip_n(&mut self, count: usize);
        fn skip_ws_to_eol(&mut self, tabs: SkipTabs) -> (usize, Result<SkipTabs, &'static str>);
        fn skip_while_non_breakz(&mut self) -> usize;
        fn skip_while_blank(&mut self) -> usize;
        fn fetch_while_is_alpha(&mut self, out: &mut String) -> usize;
        fn fetch_while_is_yaml_non_space(&mut self, out: &mut String) -> usize;
    }

    forward! {
        fn buflen(&self) -> usize;
        fn bufmaxlen(&self) -> usize;
        fn peek(&self) -> char;
        fn peek_nth(&self, n: usize) -> char;
        fn peek_opt(&self) -> Option<char>;
        fn next_is_document_indicator(&self) -> bool;
        fn next_is_document_start(&self) -> bool;
        fn next_is_document_end(&self) -> bool;
        fn next_can_be_plain_scalar(&self, in_flow: bool) -> bool;
        fn next_is_blank_or_break(&self) -> bool;
        fn next_is_blank_or_breakz(&self) -> bool;
        fn next_is_blank(&self) -> bool;
        fn next_is_break(&self) -> bool;
        fn next_is_breakz(&self) -> bool;
        fn next_is_flow(&self) -> bool;
        fn next_is_digit(&self) -> bool;
        fn next_is_alpha(&self) -> bool;
    }
}
