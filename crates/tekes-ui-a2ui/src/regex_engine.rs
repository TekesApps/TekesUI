//! Self-contained A2UI v1.0 portable ECMAScript `u` regex dialect parser,
//! 4 static ReDoS safety guards, and bounded matcher.

use std::ops::RangeInclusive;

use crate::error::{A2uiError, A2uiErrorCode};

/// Maximum pattern length in Unicode scalar values.
pub const MAX_REGEX_PATTERN_LEN: usize = 256;
/// Maximum input length in Unicode scalar values before returning `valid: false` without error.
pub const MAX_REGEX_INPUT_CODE_POINTS: usize = 4_096;
/// Maximum internal backtracking/amplification budget.
const MAX_BACKTRACK_BUDGET: usize = 4_096;

#[derive(Clone, Debug)]
struct CharClass {
    negated: bool,
    ranges: Vec<RangeInclusive<char>>,
    // Exact ASCII/meta flags to check overlaps conservatively.
    any_non_linebreak: bool,
}

impl CharClass {
    fn single(ch: char) -> Self {
        Self {
            negated: false,
            ranges: vec![ch..=ch],
            any_non_linebreak: false,
        }
    }

    fn dot() -> Self {
        Self {
            negated: false,
            ranges: Vec::new(),
            any_non_linebreak: true,
        }
    }

    fn ascii_digit() -> Self {
        Self {
            negated: false,
            ranges: vec!['0'..='9'],
            any_non_linebreak: false,
        }
    }

    fn ascii_word() -> Self {
        Self {
            negated: false,
            ranges: vec!['0'..='9', 'A'..='Z', '_'..='_', 'a'..='z'],
            any_non_linebreak: false,
        }
    }

    fn whitespace() -> Self {
        Self {
            negated: false,
            ranges: vec![
                '\t'..='\r',
                ' '..=' ',
                '\u{00A0}'..='\u{00A0}',
                '\u{1680}'..='\u{1680}',
                '\u{2000}'..='\u{200A}',
                '\u{2028}'..='\u{2029}',
                '\u{202F}'..='\u{202F}',
                '\u{205F}'..='\u{205F}',
                '\u{3000}'..='\u{3000}',
                '\u{FEFF}'..='\u{FEFF}',
            ],
            any_non_linebreak: false,
        }
    }

    fn negated(mut self) -> Self {
        self.negated = !self.negated;
        self
    }

    fn is_line_terminator(ch: char) -> bool {
        matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
    }

    fn matches(&self, ch: char) -> bool {
        let raw = if self.any_non_linebreak {
            !Self::is_line_terminator(ch)
        } else {
            self.ranges.iter().any(|r| r.contains(&ch))
        };
        if self.negated { !raw } else { raw }
    }

    fn overlaps(&self, other: &Self) -> bool {
        // Fast conservative checks for negated/dot classes.
        if self.negated || other.negated || self.any_non_linebreak || other.any_non_linebreak {
            // Check if there exists a sample char matching both.
            if self.any_non_linebreak && other.any_non_linebreak {
                return true;
            }
            if self.negated && other.negated {
                return true;
            }
            if self.any_non_linebreak && !other.negated {
                return other.ranges.iter().any(|r| {
                    !Self::is_line_terminator(*r.start()) || !Self::is_line_terminator(*r.end())
                });
            }
            if other.any_non_linebreak && !self.negated {
                return self.ranges.iter().any(|r| {
                    !Self::is_line_terminator(*r.start()) || !Self::is_line_terminator(*r.end())
                });
            }
            return true;
        }
        for a in &self.ranges {
            for b in &other.ranges {
                if a.start() <= b.end() && b.start() <= a.end() {
                    return true;
                }
            }
        }
        false
    }
}

#[derive(Clone, Debug)]
enum Anchor {
    Start,
    End,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Char(CharClass),
    Anchor(Anchor),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        inner: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
    Lookahead {
        positive: bool,
        inner: Box<Node>,
    },
}

/// Compiled A2UI v1.0 regex validated against the dialect and all 4 static ReDoS rules.
#[derive(Clone, Debug)]
pub struct CompiledA2uiRegex {
    root: Node,
}

impl CompiledA2uiRegex {
    pub fn compile(pattern: &str, surface_id: &str) -> Result<Self, A2uiError> {
        let code_points = pattern.chars().count();
        if code_points > MAX_REGEX_PATTERN_LEN {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::ExpressionError,
                surface_id,
                format!("regex pattern length {code_points} exceeds limit {MAX_REGEX_PATTERN_LEN}"),
            ));
        }
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = Parser {
            chars: &chars,
            pos: 0,
            surface_id,
            in_lookahead: false,
        };
        let root = parser.parse_alt()?;
        if parser.pos != chars.len() {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::ExpressionError,
                surface_id,
                "unexpected trailing ')' in regex pattern",
            ));
        }
        validate_redos(&root, surface_id)?;
        Ok(Self { root })
    }

    /// Evaluate using search semantics (`RegExp.prototype.test`).
    /// Inputs longer than 4,096 code points return `Ok(false)` without error.
    pub fn is_match(&self, value: &str) -> Result<bool, A2uiError> {
        let chars: Vec<char> = value
            .chars()
            .take(MAX_REGEX_INPUT_CODE_POINTS + 1)
            .collect();
        if chars.len() > MAX_REGEX_INPUT_CODE_POINTS {
            return Ok(false);
        }
        let mut budget = MatchBudget::default();
        for start in 0..=chars.len() {
            if matches_from(&self.root, &chars, start, &mut budget)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    surface_id: &'a str,
    in_lookahead: bool,
}

impl<'a> Parser<'a> {
    fn err(&self, msg: impl Into<String>) -> A2uiError {
        A2uiError::generic_surface(A2uiErrorCode::ExpressionError, self.surface_id, msg)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next_ch(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Result<Node, A2uiError> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().expect("single branch"))
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<Node, A2uiError> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ')' || ch == '|' {
                break;
            }
            let atom = self.parse_atom()?;
            let quantified = self.parse_quantifier(atom)?;
            items.push(quantified);
        }
        if items.is_empty() {
            Ok(Node::Empty)
        } else if items.len() == 1 {
            Ok(items.pop().expect("single item"))
        } else {
            Ok(Node::Seq(items))
        }
    }

    fn parse_atom(&mut self) -> Result<Node, A2uiError> {
        let Some(ch) = self.next_ch() else {
            return Err(self.err("unexpected end of regex pattern"));
        };
        match ch {
            '.' => Ok(Node::Char(CharClass::dot())),
            '^' => Ok(Node::Anchor(Anchor::Start)),
            '$' => Ok(Node::Anchor(Anchor::End)),
            '[' => self.parse_char_class(),
            '(' => self.parse_group(),
            '\\' => self.parse_escape(false),
            '*' | '+' | '?' => Err(self.err(format!("nothing to repeat before '{ch}'"))),
            other => Ok(Node::Char(CharClass::single(other))),
        }
    }

    fn parse_group(&mut self) -> Result<Node, A2uiError> {
        if self.peek() == Some('?') {
            self.pos += 1;
            let Some(kind) = self.next_ch() else {
                return Err(self.err("incomplete group syntax"));
            };
            match kind {
                ':' => {
                    let inner = self.parse_alt()?;
                    if self.next_ch() != Some(')') {
                        return Err(self.err("unclosed non-capturing group"));
                    }
                    Ok(inner)
                }
                '=' | '!' => {
                    if self.in_lookahead {
                        return Err(self.err("nested lookahead is not allowed in A2UI regex dialect"));
                    }
                    let prev = self.in_lookahead;
                    self.in_lookahead = true;
                    let inner = self.parse_alt()?;
                    self.in_lookahead = prev;
                    if self.next_ch() != Some(')') {
                        return Err(self.err("unclosed lookahead group"));
                    }
                    Ok(Node::Lookahead {
                        positive: kind == '=',
                        inner: Box::new(inner),
                    })
                }
                '<' => Err(self.err("lookbehind and named groups are not allowed in A2UI regex dialect")),
                _ => Err(self.err("inline flags and unsupported group syntax are not allowed in A2UI regex dialect")),
            }
        } else {
            let inner = self.parse_alt()?;
            if self.next_ch() != Some(')') {
                return Err(self.err("unclosed group"));
            }
            Ok(inner)
        }
    }

    fn parse_escape(&mut self, in_class: bool) -> Result<Node, A2uiError> {
        let Some(esc) = self.next_ch() else {
            return Err(self.err("trailing backslash in regex pattern"));
        };
        match esc {
            'd' => Ok(Node::Char(CharClass::ascii_digit())),
            'D' => Ok(Node::Char(CharClass::ascii_digit().negated())),
            'w' => Ok(Node::Char(CharClass::ascii_word())),
            'W' => Ok(Node::Char(CharClass::ascii_word().negated())),
            's' => Ok(Node::Char(CharClass::whitespace())),
            'S' => Ok(Node::Char(CharClass::whitespace().negated())),
            'b' if !in_class => Ok(Node::Anchor(Anchor::WordBoundary)),
            'B' if !in_class => Ok(Node::Anchor(Anchor::NotWordBoundary)),
            'n' => Ok(Node::Char(CharClass::single('\n'))),
            'r' => Ok(Node::Char(CharClass::single('\r'))),
            't' => Ok(Node::Char(CharClass::single('\t'))),
            'f' => Ok(Node::Char(CharClass::single('\u{000C}'))),
            'v' => Ok(Node::Char(CharClass::single('\u{000B}'))),
            '0' => {
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(
                        self.err("legacy octal escapes are not allowed in A2UI regex dialect")
                    );
                }
                Ok(Node::Char(CharClass::single('\0')))
            }
            '1'..='9' => {
                Err(self
                    .err("backreferences and octal escapes are not allowed in A2UI regex dialect"))
            }
            'k' => Err(self.err("named backreferences are not allowed in A2UI regex dialect")),
            'p' | 'P' => {
                Err(self.err("Unicode property escapes are not allowed in A2UI regex dialect"))
            }
            'c' => Err(self.err("\\cX control escapes are not allowed in A2UI regex dialect")),
            'x' => {
                let ch = self.parse_hex(2)?;
                Ok(Node::Char(CharClass::single(ch)))
            }
            'u' => {
                let ch = if self.peek() == Some('{') {
                    self.pos += 1;
                    let start = self.pos;
                    while let Some(c) = self.peek() {
                        if c == '}' {
                            break;
                        }
                        self.pos += 1;
                    }
                    let hex: String = self.chars[start..self.pos].iter().collect();
                    if self.next_ch() != Some('}') || hex.is_empty() {
                        return Err(self.err("invalid \\u{...} escape"));
                    }
                    let code = u32::from_str_radix(&hex, 16)
                        .map_err(|_| self.err("invalid hex in \\u{...} escape"))?;
                    char::from_u32(code)
                        .ok_or_else(|| self.err("invalid Unicode scalar in \\u{...}"))?
                } else {
                    self.parse_hex(4)?
                };
                Ok(Node::Char(CharClass::single(ch)))
            }
            syntax if "^$\\.*+?()[]{}|/-".contains(syntax) => {
                Ok(Node::Char(CharClass::single(syntax)))
            }
            _ => Err(self.err(format!(
                "unsupported escape '\\{esc}' in A2UI regex dialect"
            ))),
        }
    }

    fn parse_hex(&mut self, digits: usize) -> Result<char, A2uiError> {
        let mut s = String::with_capacity(digits);
        for _ in 0..digits {
            let Some(c) = self.next_ch() else {
                return Err(self.err("incomplete hex escape"));
            };
            s.push(c);
        }
        let code = u32::from_str_radix(&s, 16).map_err(|_| self.err("invalid hex escape"))?;
        char::from_u32(code).ok_or_else(|| self.err("invalid Unicode scalar in hex escape"))
    }

    fn parse_char_class(&mut self) -> Result<Node, A2uiError> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ']' {
                self.pos += 1;
                return Ok(Node::Char(CharClass {
                    negated,
                    ranges,
                    any_non_linebreak: false,
                }));
            }
            let first = if ch == '\\' {
                self.pos += 1;
                match self.parse_escape(true)? {
                    Node::Char(cc) => cc,
                    _ => return Err(self.err("invalid escape inside character class")),
                }
            } else {
                self.pos += 1;
                CharClass::single(ch)
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).copied() != Some(']') {
                self.pos += 1;
                let Some(end_ch) = self.next_ch() else {
                    return Err(self.err("unclosed character class"));
                };
                let end_cc = if end_ch == '\\' {
                    match self.parse_escape(true)? {
                        Node::Char(cc) => cc,
                        _ => return Err(self.err("invalid range end inside character class")),
                    }
                } else {
                    CharClass::single(end_ch)
                };
                if first.negated
                    || end_cc.negated
                    || first.ranges.len() != 1
                    || end_cc.ranges.len() != 1
                {
                    return Err(self.err("invalid character class range"));
                }
                let start_c = *first.ranges[0].start();
                let end_c = *end_cc.ranges[0].end();
                if start_c > end_c {
                    return Err(self.err("reversed character class range"));
                }
                ranges.push(start_c..=end_c);
            } else if first.negated {
                return Err(
                    self.err("negated shorthand escape inside character class is unsupported")
                );
            } else {
                ranges.extend(first.ranges);
            }
        }
        Err(self.err("unclosed character class"))
    }

    fn parse_quantifier(&mut self, inner: Node) -> Result<Node, A2uiError> {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.pos += 1;
                (0, None)
            }
            Some('+') => {
                self.pos += 1;
                (1, None)
            }
            Some('?') => {
                self.pos += 1;
                (0, Some(1))
            }
            Some('{') => {
                let save = self.pos;
                self.pos += 1;
                let min_str = self.read_digits();
                if min_str.is_empty() {
                    self.pos = save;
                    return Ok(inner);
                }
                let min: usize = min_str
                    .parse()
                    .map_err(|_| self.err("quantifier lower bound overflow"))?;
                let max = match self.peek() {
                    Some('}') => {
                        self.pos += 1;
                        Some(min)
                    }
                    Some(',') => {
                        self.pos += 1;
                        if self.peek() == Some('}') {
                            self.pos += 1;
                            None
                        } else {
                            let max_str = self.read_digits();
                            if self.next_ch() != Some('}') || max_str.is_empty() {
                                return Err(self.err("invalid brace quantifier"));
                            }
                            let max: usize = max_str
                                .parse()
                                .map_err(|_| self.err("quantifier upper bound overflow"))?;
                            if max < min {
                                return Err(self.err("quantifier upper bound below lower bound"));
                            }
                            Some(max)
                        }
                    }
                    _ => {
                        self.pos = save;
                        return Ok(inner);
                    }
                };
                (min, max)
            }
            _ => return Ok(inner),
        };
        if matches!(inner, Node::Anchor(_) | Node::Lookahead { .. }) {
            return Err(self.err("quantifier cannot apply to anchor or lookahead"));
        }
        let lazy = if self.peek() == Some('?') {
            self.pos += 1;
            true
        } else {
            false
        };
        Ok(Node::Repeat {
            inner: Box::new(inner),
            min,
            max,
            lazy,
        })
    }

    fn read_digits(&mut self) -> String {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }
}

fn contains_unbounded_quantifier(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Char(_) | Node::Anchor(_) => false,
        Node::Seq(items) | Node::Alt(items) => items.iter().any(contains_unbounded_quantifier),
        Node::Repeat { inner, max, .. } => max.is_none() || contains_unbounded_quantifier(inner),
        Node::Lookahead { inner, .. } => contains_unbounded_quantifier(inner),
    }
}

fn is_nullable(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Anchor(_) | Node::Lookahead { .. } => true,
        Node::Char(_) => false,
        Node::Seq(items) => items.iter().all(is_nullable),
        Node::Alt(items) => items.iter().any(is_nullable),
        Node::Repeat { inner, min, .. } => *min == 0 || is_nullable(inner),
    }
}

fn can_consume_char(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Anchor(_) | Node::Lookahead { .. } => false,
        Node::Char(_) => true,
        Node::Seq(items) | Node::Alt(items) => items.iter().any(can_consume_char),
        Node::Repeat { inner, max, .. } => *max != Some(0) && can_consume_char(inner),
    }
}

fn first_chars(node: &Node, out: &mut Vec<CharClass>) {
    match node {
        Node::Empty | Node::Anchor(_) | Node::Lookahead { .. } => {}
        Node::Char(cc) => out.push(cc.clone()),
        Node::Alt(branches) => {
            for b in branches {
                first_chars(b, out);
            }
        }
        Node::Seq(items) => {
            for item in items {
                first_chars(item, out);
                if !is_nullable(item) {
                    break;
                }
            }
        }
        Node::Repeat { inner, max, .. } => {
            if *max != Some(0) {
                first_chars(inner, out);
            }
        }
    }
}

fn classes_overlap(a: &[CharClass], b: &[CharClass]) -> bool {
    for ca in a {
        for cb in b {
            if ca.overlaps(cb) {
                return true;
            }
        }
    }
    false
}

fn has_overlapping_alt_branches(node: &Node) -> bool {
    match node {
        Node::Alt(branches) => {
            let firsts: Vec<Vec<CharClass>> = branches
                .iter()
                .map(|b| {
                    let mut out = Vec::new();
                    first_chars(b, &mut out);
                    out
                })
                .collect();
            for i in 0..firsts.len() {
                for j in (i + 1)..firsts.len() {
                    if classes_overlap(&firsts[i], &firsts[j]) {
                        return true;
                    }
                }
            }
            branches.iter().any(has_overlapping_alt_branches)
        }
        Node::Seq(items) => items.iter().any(has_overlapping_alt_branches),
        Node::Repeat { inner, .. } | Node::Lookahead { inner, .. } => {
            has_overlapping_alt_branches(inner)
        }
        Node::Empty | Node::Char(_) | Node::Anchor(_) => false,
    }
}

fn branching_factor(node: &Node) -> usize {
    match node {
        Node::Empty | Node::Char(_) | Node::Anchor(_) => 1,
        Node::Alt(branches) => branches
            .iter()
            .fold(0usize, |acc, b| acc.saturating_add(branching_factor(b))),
        Node::Seq(items) => items.iter().fold(1usize, |acc, item| {
            acc.saturating_mul(branching_factor(item))
        }),
        Node::Repeat { inner, max, .. } => {
            let base = branching_factor(inner);
            match max {
                Some(m) => {
                    let mut factor = 1usize;
                    for _ in 0..(*m).min(16) {
                        factor = factor.saturating_mul(base.max(1));
                        if factor > MAX_BACKTRACK_BUDGET {
                            return factor;
                        }
                    }
                    factor
                }
                None => MAX_BACKTRACK_BUDGET + 1,
            }
        }
        Node::Lookahead { inner, .. } => branching_factor(inner),
    }
}

fn validate_redos(node: &Node, surface_id: &str) -> Result<(), A2uiError> {
    let err = |msg: &'static str| {
        A2uiError::generic_surface(A2uiErrorCode::ExpressionError, surface_id, msg)
    };
    match node {
        Node::Repeat { inner, max, .. } => {
            let upper_above_1 = max.is_none_or(|m| m > 1);
            if upper_above_1 && contains_unbounded_quantifier(inner) {
                return Err(err("nested quantifier rejected by ReDoS guard"));
            }
            if upper_above_1 && is_nullable(inner) && can_consume_char(inner) {
                return Err(err(
                    "quantifier over nullable consuming subexpression rejected by ReDoS guard",
                ));
            }
            if !can_consume_char(inner) && max.is_none_or(|m| m > 16) {
                return Err(err("zero-width repetition exceeds safe bound"));
            }
            if max.is_none() && has_overlapping_alt_branches(inner) {
                return Err(err(
                    "unbounded quantifier over overlapping alternation rejected by ReDoS guard",
                ));
            }
            if max.is_some_and(|m| m > 1) && branching_factor(node) > MAX_BACKTRACK_BUDGET {
                return Err(err(
                    "bounded quantifier branching factor exceeds ReDoS budget",
                ));
            }
            validate_redos(inner, surface_id)?;
        }
        Node::Seq(items) => {
            for item in items {
                validate_redos(item, surface_id)?;
            }
            // Rule 4: adjacent unbounded-quantified atoms with overlapping charsets
            // separated only by nullable/zero-width items.
            for i in 0..items.len() {
                if !matches!(items[i], Node::Repeat { max: None, .. }) {
                    continue;
                }
                let mut left_chars = Vec::new();
                first_chars(&items[i], &mut left_chars);
                for right in &items[(i + 1)..] {
                    if matches!(right, Node::Repeat { max: None, .. }) {
                        let mut right_chars = Vec::new();
                        first_chars(right, &mut right_chars);
                        if classes_overlap(&left_chars, &right_chars) {
                            return Err(err(
                                "adjacent overlapping unbounded quantifiers rejected by ReDoS guard",
                            ));
                        }
                    }
                    if !is_nullable(right) {
                        break;
                    }
                }
            }
        }
        Node::Alt(branches) => {
            for b in branches {
                validate_redos(b, surface_id)?;
            }
        }
        Node::Lookahead { inner, .. } => {
            validate_redos(inner, surface_id)?;
        }
        Node::Empty | Node::Char(_) | Node::Anchor(_) => {}
    }
    Ok(())
}

fn is_ascii_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

// Track failed alternatives separately from linear input traversal. A valid
// 4096-character match must not need 4096 nested Rust calls.
#[derive(Default)]
struct MatchBudget {
    steps: usize,
    backtracks: usize,
}

impl MatchBudget {
    fn exhausted() -> A2uiError {
        A2uiError::generic_surface(
            A2uiErrorCode::ExpressionError,
            "",
            "regex evaluation exceeded backtracking budget",
        )
    }
}

#[derive(Clone, Copy)]
enum Pending<'a> {
    Visit(&'a Node),
    Repeat(&'a Node, usize),
}

fn matches_from(
    root: &Node,
    chars: &[char],
    start: usize,
    budget: &mut MatchBudget,
) -> Result<bool, A2uiError> {
    let mut alternatives = Vec::new();
    let mut pending = vec![Pending::Visit(root)];
    let mut pos = start;
    loop {
        let Some(step) = pending.pop() else {
            return Ok(true);
        };
        budget.steps += 1;
        if budget.steps > MAX_BACKTRACK_BUDGET * 16 {
            return Err(MatchBudget::exhausted());
        }
        let (node, count) = match step {
            Pending::Visit(node) => (node, 0),
            Pending::Repeat(node, count) => (node, count),
        };
        let matched = match node {
            Node::Empty => true,
            Node::Char(cc) => {
                if chars.get(pos).is_some_and(|&ch| cc.matches(ch)) {
                    pos += 1;
                    true
                } else {
                    false
                }
            }
            Node::Anchor(anchor) => match anchor {
                Anchor::Start => pos == 0,
                Anchor::End => pos == chars.len(),
                Anchor::WordBoundary | Anchor::NotWordBoundary => {
                    let prev = pos
                        .checked_sub(1)
                        .and_then(|i| chars.get(i))
                        .is_some_and(|c| is_ascii_word(*c));
                    let next = chars.get(pos).is_some_and(|c| is_ascii_word(*c));
                    (prev != next) == matches!(anchor, Anchor::WordBoundary)
                }
            },
            Node::Seq(items) => {
                pending.extend(items.iter().rev().map(Pending::Visit));
                true
            }
            Node::Alt(branches) => {
                for branch in branches.iter().skip(1).rev() {
                    if alternatives.len() >= MAX_BACKTRACK_BUDGET {
                        return Err(MatchBudget::exhausted());
                    }
                    let mut retry = pending.clone();
                    retry.push(Pending::Visit(branch));
                    alternatives.push((pos, retry));
                }
                pending.push(Pending::Visit(&branches[0]));
                true
            }
            Node::Repeat {
                inner,
                min,
                max,
                lazy,
            } => {
                if max.is_none_or(|m| count < m) && (pos < chars.len() || count < *min) {
                    let next = [Pending::Repeat(node, count + 1), Pending::Visit(inner)];
                    if count < *min {
                        pending.extend(next);
                    } else {
                        if alternatives.len() >= MAX_BACKTRACK_BUDGET {
                            return Err(MatchBudget::exhausted());
                        }
                        let mut retry = pending.clone();
                        if *lazy {
                            retry.extend(next);
                        } else {
                            pending.extend(next);
                        }
                        alternatives.push((pos, retry));
                    }
                }
                true
            }
            // The parser disallows nested lookahead. Share the budget across the assertion.
            Node::Lookahead { positive, inner } => {
                matches_from(inner, chars, pos, budget)? == *positive
            }
        };
        if !matched {
            let Some((retry_pos, retry)) = alternatives.pop() else {
                return Ok(false);
            };
            budget.backtracks += 1;
            if budget.backtracks > MAX_BACKTRACK_BUDGET {
                return Err(MatchBudget::exhausted());
            }
            pos = retry_pos;
            pending = retry;
        }
    }
}
