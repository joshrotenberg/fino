//! A limit on how many tokens the YAML scanner reads before it returns one.
//!
//! The scanner keeps every token of a flow collection that may still turn out
//! to be a mapping key. It has no limit of its own and does not show how much
//! it holds, so this input counts the tokens it starts.
use std::cell::{Cell, RefCell};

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

/// The scanner has no call for a new token, but only there does it look at one
/// character, then at once at four, and then ask for the end of the input. A
/// quoted scalar does the same at each word, except that it asks for a blank
/// after the one character.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    LookedAtOne,
    AtToken,
    Other,
}

pub(super) struct LimitedInput<'input> {
    text: StrInput<'input>,
    tokens: &'input ReadAhead,
    step: Cell<Step>,
    /// Whether each open bracket is a list.
    lists: RefCell<Vec<bool>>,
}

impl<'input> LimitedInput<'input> {
    pub(super) fn new(text: &'input str, tokens: &'input ReadAhead) -> Self {
        Self {
            text: StrInput::new(text),
            tokens,
            step: Cell::new(Step::Other),
            lists: RefCell::default(),
        }
    }

    /// The most tokens that the scanner queues for the one that starts here. A
    /// `:` also marks the key before it. In a list it makes a map of one pair,
    /// which has a start and an end.
    fn weight(&self) -> usize {
        let mut lists = self.lists.borrow_mut();
        match self.text.peek() {
            open @ ('[' | '{') => lists.push(open == '['),
            ']' | '}' => {
                lists.pop();
            }
            ':' => return if lists.last() == Some(&true) { 4 } else { 2 },
            _ => {}
        }
        1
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
        self.step.set(match (count, self.step.get()) {
            (1, _) => Step::LookedAtOne,
            (4, Step::LookedAtOne | Step::AtToken) => Step::AtToken,
            _ => Step::Other,
        });
        self.text.lookahead(count);
    }

    /// At a new token over the limit, the input ends. The parser then returns the
    /// events that it holds, so the caller learns where the collection starts.
    #[inline]
    fn next_is_z(&self) -> bool {
        if self.step.replace(Step::Other) == Step::AtToken {
            self.tokens.0.set(self.tokens.0.get() + self.weight());
            if self.tokens.exceeded() {
                return true;
            }
        }
        self.text.next_is_z()
    }

    #[inline]
    fn next_is_blank(&self) -> bool {
        self.step.set(Step::Other);
        self.text.next_is_blank()
    }

    #[inline]
    fn skip(&mut self) {
        self.step.set(Step::Other);
        self.text.skip();
    }

    forward! {
        fn raw_read_ch(&mut self) -> char;
        fn raw_read_non_breakz_ch(&mut self) -> Option<char>;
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
        fn next_is_break(&self) -> bool;
        fn next_is_breakz(&self) -> bool;
        fn next_is_flow(&self) -> bool;
        fn next_is_digit(&self) -> bool;
        fn next_is_alpha(&self) -> bool;
    }
}
