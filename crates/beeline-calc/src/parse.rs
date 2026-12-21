//! Lexer and recursive-descent parser. Typed text only ever becomes this AST;
//! nothing is executed.

/// Longest input treated as a possible calculation (characters).
pub const MAX_INPUT: usize = 256;
/// Deepest nesting of brackets, signs and powers.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Sqrt,
    Abs,
    Round,
    Ln,
    Log,
    Sin,
    Cos,
    Tan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constant {
    Pi,
    E,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Debug, PartialEq)]
pub enum Expr {
    /// A number as typed, with `.` as the decimal point.
    Number(String),
    Constant(Constant),
    Neg(Box<Expr>),
    /// `x%`: a hundredth of `x`, except right of `+`/`−`, where it is a share of the left side.
    Percent(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(Func, Box<Expr>),
}

impl Expr {
    /// `10%` or `−10%`: the right side of `200 + 10%`.
    pub fn is_percent(&self) -> bool {
        match self {
            Expr::Percent(_) => true,
            Expr::Neg(inner) => inner.is_percent(),
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Number(String),
    Word(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Percent,
    Open,
    Close,
}

fn lex(input: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c.is_ascii_digit() || c == '.' || c == ',' {
            let mut number = String::new();
            let mut point = false;
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    number.push(d);
                } else if d == '.' || d == ',' {
                    // One decimal point; thousands separators are not accepted.
                    if point {
                        return None;
                    }
                    point = true;
                    number.push('.');
                } else {
                    break;
                }
                chars.next();
            }
            if number == "." {
                return None;
            }
            tokens.push(Token::Number(number));
        } else if c.is_ascii_alphabetic() {
            let mut word = String::new();
            while let Some(&d) = chars.peek() {
                if !d.is_ascii_alphabetic() {
                    break;
                }
                word.push(d.to_ascii_lowercase());
                chars.next();
            }
            tokens.push(Token::Word(word));
        } else {
            tokens.push(match c {
                '+' => Token::Plus,
                '-' | '\u{2212}' => Token::Minus,
                '*' | '\u{00d7}' => Token::Star,
                '/' | '\u{00f7}' => Token::Slash,
                '^' => Token::Caret,
                '%' => Token::Percent,
                '(' => Token::Open,
                ')' => Token::Close,
                _ => return None,
            });
            chars.next();
        }
    }
    Some(tokens)
}

/// Parses a whole calculation. `None` when the text is not a complete expression
/// or contains no operator or function (a lone number is a search, not a sum).
pub fn parse(input: &str, require_operation: bool) -> Option<Expr> {
    if input.chars().count() > MAX_INPUT {
        return None;
    }
    let tokens = lex(input)?;
    let mut parser = Parser { tokens, at: 0, depth: 0, operations: 0 };
    let expr = parser.sum()?;
    (parser.at == parser.tokens.len() && (parser.operations > 0 || !require_operation)).then_some(expr)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    operations: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, token: &Token) -> bool {
        if self.peek() == Some(token) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn previous_is_close(&self) -> bool {
        self.at > 0 && self.tokens.get(self.at - 1) == Some(&Token::Close)
    }

    fn sum(&mut self) -> Option<Expr> {
        let mut left = self.product()?;
        loop {
            let op = if self.eat(&Token::Plus) {
                BinOp::Add
            } else if self.eat(&Token::Minus) {
                BinOp::Sub
            } else {
                return Some(left);
            };
            self.operations += 1;
            let right = self.product()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn product(&mut self) -> Option<Expr> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => {
                    self.at += 1;
                    BinOp::Mul
                }
                Some(Token::Slash) => {
                    self.at += 1;
                    BinOp::Div
                }
                // `50% of 80`
                Some(Token::Word(w)) if w == "of" && left.is_percent() => {
                    self.at += 1;
                    BinOp::Mul
                }
                // Implied multiplication: `2(3+4)`, `2pi`, `(1+2)(3+4)`, `(1+2)3`.
                Some(Token::Open) => BinOp::Mul,
                Some(Token::Word(w)) if w != "of" => BinOp::Mul,
                Some(Token::Number(_)) if self.previous_is_close() => BinOp::Mul,
                _ => return Some(left),
            };
            self.operations += 1;
            let right = self.unary()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let expr = if self.eat(&Token::Minus) {
            Expr::Neg(Box::new(self.unary()?))
        } else if self.eat(&Token::Plus) {
            self.unary()?
        } else {
            self.power()?
        };
        self.depth -= 1;
        Some(expr)
    }

    /// `^` binds tighter than a leading minus (`-2^2` = −4) and is right-associative.
    fn power(&mut self) -> Option<Expr> {
        let base = self.postfix()?;
        if self.eat(&Token::Caret) {
            self.operations += 1;
            let exponent = self.unary()?;
            return Some(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(exponent)));
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<Expr> {
        let value = self.primary()?;
        if self.eat(&Token::Percent) {
            self.operations += 1;
            return Some(Expr::Percent(Box::new(value)));
        }
        Some(value)
    }

    fn primary(&mut self) -> Option<Expr> {
        let token = self.tokens.get(self.at)?;
        self.at += 1;
        match token {
            Token::Number(n) => Some(Expr::Number(n.clone())),
            Token::Open => {
                let inner = self.sum()?;
                self.eat(&Token::Close).then_some(inner)
            }
            Token::Word(w) => {
                let func = match w.as_str() {
                    "pi" => return Some(Expr::Constant(Constant::Pi)),
                    "e" => return Some(Expr::Constant(Constant::E)),
                    "sqrt" => Func::Sqrt,
                    "abs" => Func::Abs,
                    "round" => Func::Round,
                    "ln" => Func::Ln,
                    "log" => Func::Log,
                    "sin" => Func::Sin,
                    "cos" => Func::Cos,
                    "tan" => Func::Tan,
                    _ => return None,
                };
                if !self.eat(&Token::Open) {
                    return None;
                }
                self.operations += 1;
                let arg = self.sum()?;
                self.eat(&Token::Close).then(|| Expr::Call(func, Box::new(arg)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lone_numbers_and_unknown_words_are_not_calculations() {
        for text in ["", "5", "-5", "3.14", "pi", "e", "(5)", "terminal", "5 apples", "2x3", "1,234.5", "sqrt 16", "3 of 4"] {
            assert_eq!(parse(text, true), None, "{text}");
        }
    }

    #[test]
    fn incomplete_input_is_not_a_calculation() {
        for text in ["25 *", "(2+3", "2+", "sqrt(", "sin(30", "2^", "*3", ")"] {
            assert_eq!(parse(text, true), None, "{text}");
        }
    }

    #[test]
    fn nesting_and_length_are_limited() {
        let deep = format!("{}1{}", "(".repeat(70), ")".repeat(70));
        assert_eq!(parse(&format!("{deep}+1"), true), None);
        let ok = format!("{}1{}+1", "(".repeat(20), ")".repeat(20));
        assert!(parse(&ok, true).is_some());
        assert_eq!(parse(&"1+".repeat(200), true), None);
    }
}
