//! Tokenizer and recursive-descent parser for the Python expression subset
//! accepted by the math expression language. No code is ever executed.

use crate::value::{Bin, Cmp, Func, V};

/// Placeholder delimiters used for rewritten series names inside the
/// rewritten source. They are never valid in user input.
pub(crate) const PH_START: char = '\u{1}';
pub(crate) const PH_END: char = '\u{2}';

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Const(V),
    Name(String),
    /// Reference to a rewritten series value by scan-op index.
    OpRef(usize),
    Neg(Box<Node>),
    Pos(Box<Node>),
    Not(Box<Node>),
    Bin(Bin, Box<Node>, Box<Node>),
    /// Chained comparison: first operand, then (operator, operand) pairs.
    Cmp(Box<Node>, Vec<(Cmp, Node)>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    IfElse(Box<Node>, Box<Node>, Box<Node>),
    Call(String, Vec<Node>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The expression is empty (Artisan returns -1 for this).
    Empty,
    /// The text is not valid in the supported subset.
    Syntax(String),
    /// Valid Python, but outside the supported subset.
    Unsupported(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Empty => write!(f, "empty expression"),
            ParseError::Syntax(s) => write!(f, "syntax error: {s}"),
            ParseError::Unsupported(s) => write!(f, "unsupported: {s}"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(V),
    Name(String),
    OpRef(usize),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    And,
    Or,
    Not,
    If,
    Else,
    Eof,
}

fn syntax<T>(msg: &str) -> Result<T, ParseError> {
    Err(ParseError::Syntax(msg.to_string()))
}

fn lex(src: &str) -> Result<Vec<Tok>, ParseError> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == PH_START {
            let mut j = i + 1;
            let mut n: usize = 0;
            while j < chars.len() && chars[j].is_ascii_digit() {
                n = n * 10 + chars[j].to_digit(10).unwrap_or(0) as usize;
                j += 1;
            }
            if j >= chars.len() || chars[j] != PH_END {
                return syntax("bad placeholder");
            }
            toks.push(Tok::OpRef(n));
            i = j + 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let mut is_float = false;
            if i < chars.len() && chars[i] == '.' {
                is_float = true;
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    is_float = true;
                    i = j;
                }
            }
            if i < chars.len() && (chars[i] == 'j' || chars[i] == 'J' || chars[i] == '_' || chars[i].is_alphabetic()) {
                return Err(ParseError::Unsupported("complex literal or suffix".into()));
            }
            let text: String = chars[start..i].iter().collect();
            if is_float {
                let f: f64 = text.parse().map_err(|_| ParseError::Syntax(text.clone()))?;
                toks.push(Tok::Num(V::Float(f)));
            } else {
                if text.len() > 1 && text.starts_with('0') && text.chars().any(|d| d != '0') {
                    return syntax("leading zeros in decimal literal");
                }
                match text.parse::<i64>() {
                    Ok(v) => toks.push(Tok::Num(V::Int(v))),
                    Err(_) => toks.push(Tok::Num(V::Float(text.parse::<f64>().unwrap_or(f64::INFINITY)))),
                }
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            toks.push(match word.as_str() {
                "and" => Tok::And,
                "or" => Tok::Or,
                "not" => Tok::Not,
                "if" => Tok::If,
                "else" => Tok::Else,
                "True" => Tok::Num(V::Int(1)),
                "False" => Tok::Num(V::Int(0)),
                "None" => Tok::Num(V::None),
                _ => Tok::Name(word),
            });
        } else {
            let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            let op2 = ["**", "//", "<=", ">=", "==", "!="].iter().find(|o| **o == two);
            if let Some(o) = op2 {
                toks.push(Tok::Op(o));
                i += 2;
                continue;
            }
            let t = match c {
                '+' => Tok::Op("+"),
                '-' => Tok::Op("-"),
                '*' => Tok::Op("*"),
                '/' => Tok::Op("/"),
                '%' => Tok::Op("%"),
                '<' => Tok::Op("<"),
                '>' => Tok::Op(">"),
                '(' => Tok::LParen,
                ')' => Tok::RParen,
                ',' => Tok::Comma,
                '&' | '|' | '^' | '~' | '[' | ']' | '{' | '}' | '=' | '!' | '@' => {
                    return Err(ParseError::Unsupported(format!("operator {c:?}")));
                }
                _ => return syntax("invalid character"),
            };
            toks.push(t);
            i += 1;
        }
    }
    toks.push(Tok::Eof);
    Ok(toks)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }

    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn expect(&mut self, t: &Tok) -> Result<(), ParseError> {
        if self.peek() == t {
            self.bump();
            Ok(())
        } else {
            syntax("unexpected token")
        }
    }

    // test := or_test ['if' or_test 'else' test]
    fn test(&mut self) -> Result<Node, ParseError> {
        let body = self.or_test()?;
        if *self.peek() == Tok::If {
            self.bump();
            let cond = self.or_test()?;
            self.expect(&Tok::Else)?;
            let other = self.test()?;
            return Ok(Node::IfElse(Box::new(cond), Box::new(body), Box::new(other)));
        }
        Ok(body)
    }

    fn or_test(&mut self) -> Result<Node, ParseError> {
        let mut left = self.and_test()?;
        while *self.peek() == Tok::Or {
            self.bump();
            let right = self.and_test()?;
            left = Node::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and_test(&mut self) -> Result<Node, ParseError> {
        let mut left = self.not_test()?;
        while *self.peek() == Tok::And {
            self.bump();
            let right = self.not_test()?;
            left = Node::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn not_test(&mut self) -> Result<Node, ParseError> {
        if *self.peek() == Tok::Not {
            self.bump();
            return Ok(Node::Not(Box::new(self.not_test()?)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Node, ParseError> {
        let first = self.arith()?;
        let mut rest = Vec::new();
        loop {
            let op = match self.peek() {
                Tok::Op("<") => Cmp::Lt,
                Tok::Op("<=") => Cmp::Le,
                Tok::Op(">") => Cmp::Gt,
                Tok::Op(">=") => Cmp::Ge,
                Tok::Op("==") => Cmp::Eq,
                Tok::Op("!=") => Cmp::Ne,
                _ => break,
            };
            self.bump();
            rest.push((op, self.arith()?));
        }
        if rest.is_empty() {
            Ok(first)
        } else {
            Ok(Node::Cmp(Box::new(first), rest))
        }
    }

    fn arith(&mut self) -> Result<Node, ParseError> {
        let mut left = self.term()?;
        loop {
            let op = match self.peek() {
                Tok::Op("+") => Bin::Add,
                Tok::Op("-") => Bin::Sub,
                _ => break,
            };
            self.bump();
            let right = self.term()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Node, ParseError> {
        let mut left = self.factor()?;
        loop {
            let op = match self.peek() {
                Tok::Op("*") => Bin::Mul,
                Tok::Op("/") => Bin::Div,
                Tok::Op("//") => Bin::FloorDiv,
                Tok::Op("%") => Bin::Mod,
                _ => break,
            };
            self.bump();
            let right = self.factor()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    // factor := ('+'|'-') factor | power
    fn factor(&mut self) -> Result<Node, ParseError> {
        match self.peek() {
            Tok::Op("-") => {
                self.bump();
                Ok(Node::Neg(Box::new(self.factor()?)))
            }
            Tok::Op("+") => {
                self.bump();
                Ok(Node::Pos(Box::new(self.factor()?)))
            }
            _ => self.power(),
        }
    }

    // power := atom_expr ['**' factor]
    fn power(&mut self) -> Result<Node, ParseError> {
        let base = self.atom_expr()?;
        if *self.peek() == Tok::Op("**") {
            self.bump();
            let exp = self.factor()?;
            return Ok(Node::Bin(Bin::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn atom_expr(&mut self) -> Result<Node, ParseError> {
        let atom = self.atom()?;
        if let Node::Name(name) = &atom {
            if *self.peek() == Tok::LParen {
                let name = name.clone();
                self.bump();
                let mut args = Vec::new();
                if *self.peek() != Tok::RParen {
                    args.push(self.test()?);
                    while *self.peek() == Tok::Comma {
                        self.bump();
                        if *self.peek() == Tok::RParen {
                            break;
                        }
                        args.push(self.test()?);
                    }
                }
                self.expect(&Tok::RParen)?;
                return Ok(Node::Call(name, args));
            }
        }
        Ok(atom)
    }

    fn atom(&mut self) -> Result<Node, ParseError> {
        match self.bump() {
            Tok::Num(v) => Ok(Node::Const(v)),
            Tok::Name(n) => Ok(Node::Name(n)),
            Tok::OpRef(i) => Ok(Node::OpRef(i)),
            Tok::LParen => {
                let inner = self.test()?;
                self.expect(&Tok::RParen)?;
                Ok(inner)
            }
            _ => syntax("unexpected token in expression"),
        }
    }
}

/// Parses a rewritten expression (placeholders already substituted).
pub(crate) fn parse_expr(src: &str) -> Result<Node, ParseError> {
    let toks = lex(src)?;
    let mut p = Parser { toks, pos: 0 };
    let node = p.test()?;
    if *p.peek() != Tok::Eof {
        return syntax("trailing tokens");
    }
    Ok(node)
}

/// Parses the body of a bracketed index such as `Y1{CHARGE+1}`.
pub(crate) fn parse_body(src: &str) -> Option<Node> {
    parse_expr(src).ok()
}

/// Returns the builtin function bound to a namespace name, if any.
pub(crate) fn builtin(name: &str) -> Option<Func> {
    Some(match name {
        "min" => Func::Min,
        "max" => Func::Max,
        "sin" => Func::Sin,
        "cos" => Func::Cos,
        "tan" => Func::Tan,
        "pow" => Func::Pow,
        "exp" => Func::Exp,
        "abs" => Func::Abs,
        "acos" => Func::Acos,
        "asin" => Func::Asin,
        "atan" => Func::Atan,
        "log" => Func::Log,
        "radians" => Func::Radians,
        "sqrt" => Func::Sqrt,
        "degrees" => Func::Degrees,
        "bit" => Func::Bit,
        _ => return None,
    })
}
