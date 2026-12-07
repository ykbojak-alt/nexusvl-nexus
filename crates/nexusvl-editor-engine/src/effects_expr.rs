//! The expression language inside a package template's ~{...}~ slots.
//!
//! Port of Concat's ~concat-effects/src/expr.rs~ (W-073-P4-ENGINE-M1):
//! numbers, the parameters, arithmetic, comparison and a fixed set of
//! functions. Small on purpose — an expression can only ever evaluate
//! to a number or a formatted number, which is what makes it safe to
//! let a package drive the ffmpeg chain.

use std::collections::BTreeMap;
use std::fmt;

/// What an expression evaluates to.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    /// A whole number: the result of ~round~, or arithmetic on whole
    /// numbers.
    Int(i64),
    /// A real number.
    Float(f64),
    /// Text, from ~fixed~. Only ever substituted, never computed with.
    Text(String),
}

impl Value {
    fn as_f64(&self, what: &str) -> Result<f64, String> {
        match self {
            Value::Int(n) => Ok(*n as f64),
            Value::Float(x) => Ok(*x),
            Value::Text(_) => Err(format!("{what}: text where a number was needed")),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Text(s) => f.write_str(s),
        }
    }
}

/// The binary operators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

impl Op {
    /// Binding power: comparisons bind loosest, then ~+~ / ~-~, then
    /// ~*~ / ~/~.
    fn precedence(self) -> u8 {
        match self {
            Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne => 1,
            Op::Add | Op::Sub => 2,
            Op::Mul | Op::Div => 3,
        }
    }
}

/// A parsed expression.
#[derive(Clone, PartialEq, Debug)]
pub enum Expr {
    /// A literal number.
    Number(f64),
    /// A parameter, a ~let~ binding, or ~index~.
    Name(String),
    /// Negation.
    Neg(Box<Expr>),
    /// A binary operator applied to two operands.
    Binary(Op, Box<Expr>, Box<Expr>),
    /// A function call.
    Call(String, Vec<Expr>),
}

/// Parse an expression.
pub fn parse(source: &str) -> Result<Expr, String> {
    let tokens = tokenize(source)?;
    let mut p = Parser { tokens, i: 0 };
    let expr = p.expr(0)?;
    if p.i != p.tokens.len() {
        return Err(format!("trailing input in {source}"));
    }
    Ok(expr)
}

/// Evaluate an expression against an environment.
pub fn eval(expr: &Expr, env: &BTreeMap<String, Value>) -> Result<Value, String> {
    match expr {
        Expr::Number(n) => Ok(Value::Float(*n)),
        Expr::Name(name) => env
            .get(name)
            .cloned()
            .ok_or_else(|| format!("unknown name {name}")),
        Expr::Neg(inner) => match eval(inner, env)? {
            Value::Int(n) => Ok(n.checked_neg().map_or(Value::Float(-(n as f64)), Value::Int)),
            Value::Float(x) => Ok(Value::Float(-x)),
            Value::Text(_) => Err("cannot negate text".to_owned()),
        },
        Expr::Binary(op, left, right) => {
            let l = eval(left, env)?;
            let r = eval(right, env)?;
            binary(*op, &l, &r)
        }
        Expr::Call(name, args) => {
            let values: Vec<Value> = args
                .iter()
                .map(|a| eval(a, env))
                .collect::<Result<Vec<_>, _>>()?;
            call(name, &values)
        }
    }
}

/// ~value~ with exactly ~digits~ decimals. Negative zero prints unsigned,
/// so a slider at 0 never emits ~-0.00~.
pub fn fixed(value: f64, digits: usize) -> String {
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:.digits$}")
}

fn binary(op: Op, left: &Value, right: &Value) -> Result<Value, String> {
    if let (Value::Int(a), Value::Int(b)) = (left, right) {
        let (a, b) = (*a, *b);
        // A sum, difference or product past the integers is the true
        // value as a float, not a wrap.
        let exact =
            |checked: Option<i64>, wide: f64| checked.map_or(Value::Float(wide), Value::Int);
        return Ok(match op {
            Op::Add => exact(a.checked_add(b), a as f64 + b as f64),
            Op::Sub => exact(a.checked_sub(b), a as f64 - b as f64),
            Op::Mul => exact(a.checked_mul(b), a as f64 * b as f64),
            Op::Div => Value::Float(a as f64 / b as f64),
            Op::Lt => Value::Int(i64::from(a < b)),
            Op::Gt => Value::Int(i64::from(a > b)),
            Op::Le => Value::Int(i64::from(a <= b)),
            Op::Ge => Value::Int(i64::from(a >= b)),
            Op::Eq => Value::Int(i64::from(a == b)),
            Op::Ne => Value::Int(i64::from(a != b)),
        });
    }
    let a = left.as_f64("arithmetic")?;
    let b = right.as_f64("arithmetic")?;
    Ok(match op {
        Op::Add => Value::Float(a + b),
        Op::Sub => Value::Float(a - b),
        Op::Mul => Value::Float(a * b),
        Op::Div => Value::Float(a / b),
        Op::Lt => Value::Int(i64::from(a < b)),
        Op::Gt => Value::Int(i64::from(a > b)),
        Op::Le => Value::Int(i64::from(a <= b)),
        Op::Ge => Value::Int(i64::from(a >= b)),
        Op::Eq => Value::Int(i64::from(a == b)),
        Op::Ne => Value::Int(i64::from(a != b)),
    })
}

/// The functions an expression may call, with their arities.
const FUNCTIONS: &[(&str, usize)] = &[
    ("if", 3),
    ("clamp", 3),
    ("min", 2),
    ("max", 2),
    ("abs", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("sqrt", 1),
    ("pow", 2),
    ("fixed", 2),
];

fn call(name: &str, args: &[Value]) -> Result<Value, String> {
    let arity = FUNCTIONS
        .iter()
        .find(|(f, _)| *f == name)
        .map(|(_, n)| *n)
        .ok_or_else(|| format!("unknown function {name}"))?;
    if args.len() != arity {
        return Err(format!("{name} takes {arity} arguments, got {}", args.len()));
    }
    match name {
        "if" => {
            let cond = args[0].as_f64("if")?;
            Ok(if cond != 0.0 { args[1].clone() } else { args[2].clone() })
        }
        "clamp" => {
            let x = args[0].as_f64("clamp")?;
            let lo = args[1].as_f64("clamp")?;
            let hi = args[2].as_f64("clamp")?;
            Ok(Value::Float(x.max(lo).min(hi)))
        }
        "min" => Ok(Value::Float(
            args[0].as_f64("min")?.min(args[1].as_f64("min")?),
        )),
        "max" => Ok(Value::Float(
            args[0].as_f64("max")?.max(args[1].as_f64("max")?),
        )),
        "abs" => match &args[0] {
            Value::Int(n) => Ok(Value::Int(n.abs())),
            other => Ok(Value::Float(other.as_f64("abs")?.abs())),
        },
        "floor" => Ok(Value::Int(args[0].as_f64("floor")?.floor() as i64)),
        "ceil" => Ok(Value::Int(args[0].as_f64("ceil")?.ceil() as i64)),
        // Nearest integer, halves away from zero.
        "round" => Ok(Value::Int(args[0].as_f64("round")?.round() as i64)),
        "sqrt" => Ok(Value::Float(args[0].as_f64("sqrt")?.sqrt())),
        "pow" => Ok(Value::Float(
            args[0].as_f64("pow")?.powf(args[1].as_f64("pow")?),
        )),
        "fixed" => {
            let digits = args[1].as_f64("fixed")?;
            if digits < 0.0 || digits.fract() != 0.0 || digits > 20.0 {
                return Err(format!("fixed: {digits} is not a digit count"));
            }
            Ok(Value::Text(fixed(args[0].as_f64("fixed")?, digits as usize)))
        }
        _ => Err(format!("unknown function {name}")),
    }
}

// ─── parsing ───────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Number(f64),
    Ident(String),
    Op(Op),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                out.push(Token::Plus);
                i += 1;
            }
            '-' => {
                out.push(Token::Minus);
                i += 1;
            }
            '*' => {
                out.push(Token::Star);
                i += 1;
            }
            '/' => {
                out.push(Token::Slash);
                i += 1;
            }
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            '<' | '>' | '=' | '!' => {
                let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
                let op = match two.as_str() {
                    "<=" => Some(Op::Le),
                    ">=" => Some(Op::Ge),
                    "==" => Some(Op::Eq),
                    "!=" => Some(Op::Ne),
                    _ => None,
                };
                match op {
                    Some(op) => {
                        out.push(Token::Op(op));
                        i += 2;
                    }
                    None => {
                        let one = match c {
                            '<' => Op::Lt,
                            '>' => Op::Gt,
                            _ => return Err(format!("unexpected character {c}")),
                        };
                        out.push(Token::Op(one));
                        i += 1;
                    }
                }
            }
            '"' => return Err("strings are not allowed in expressions".to_owned()),
            _ if c.is_ascii_digit() || c == '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let n = text
                    .parse::<f64>()
                    .map_err(|_| format!("bad number {text}"))?;
                out.push(Token::Number(n));
            }
            _ if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
                {
                    i += 1;
                }
                out.push(Token::Ident(chars[start..i].iter().collect()));
            }
            _ => return Err(format!("unexpected character {c}")),
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.i)
    }

    fn expr(&mut self, min_prec: u8) -> Result<Expr, String> {
        let mut lhs = self.term()?;
        loop {
            let op = match self.peek() {
                Some(Token::Op(op)) => *op,
                Some(Token::Plus) => Op::Add,
                Some(Token::Minus) => Op::Sub,
                _ => break,
            };
            let prec = op.precedence();
            if prec < min_prec {
                break;
            }
            self.i += 1;
            let rhs = self.expr(prec + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut lhs = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Op(op)) => *op,
                Some(Token::Star) => Op::Mul,
                Some(Token::Slash) => Op::Div,
                _ => break,
            };
            let prec = op.precedence();
            // Only multiplication and division bind inside a term.
            if prec < 3 {
                break;
            }
            self.i += 1;
            let rhs = self.expr(prec + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if let Some(Token::Minus) = self.peek() {
            self.i += 1;
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Token::Number(n)) => {
                self.i += 1;
                Ok(Expr::Number(n))
            }
            Some(Token::Ident(name)) => {
                self.i += 1;
                if !matches!(self.peek(), Some(Token::LParen)) {
                    return Ok(Expr::Name(name));
                }
                self.i += 1;
                let mut args = Vec::new();
                if !matches!(self.peek(), Some(Token::RParen)) {
                    loop {
                        args.push(self.expr(0)?);
                        if matches!(self.peek(), Some(Token::Comma)) {
                            self.i += 1;
                            continue;
                        }
                        break;
                    }
                }
                match self.peek() {
                    Some(Token::RParen) => {
                        self.i += 1;
                        Ok(Expr::Call(name, args))
                    }
                    _ => Err(format!("expected ) in call to {name}")),
                }
            }
            Some(Token::LParen) => {
                self.i += 1;
                let e = self.expr(0)?;
                match self.peek() {
                    Some(Token::RParen) => {
                        self.i += 1;
                        Ok(e)
                    }
                    _ => Err("expected )".to_owned()),
                }
            }
            other => Err(format!("unexpected token {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, f64)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), Value::Float(*v)))
            .collect()
    }

    fn eval_str(source: &str, env: &BTreeMap<String, Value>) -> String {
        let e = parse(source).expect("parse");
        eval(&e, env).expect("eval").to_string()
    }

    #[test]
    fn arithmetic_and_precedence() {
        let e = env(&[]);
        assert_eq!(eval_str("1 + 2 * 3", &e), "7");
        assert_eq!(eval_str("(1 + 2) * 3", &e), "9");
        assert_eq!(eval_str("7 / 2", &e), "3.5");
        assert_eq!(eval_str("-3 + 1", &e), "-2");
    }

    #[test]
    fn names_come_from_the_environment() {
        let e = env(&[("warmth", 5.0)]);
        assert_eq!(eval_str("2 + warmth * 0.4", &e), "4");
        let parsed = parse("unknown").unwrap();
        assert!(eval(&parsed, &e).is_err());
    }

    #[test]
    fn fixed_and_round() {
        let e = env(&[("warmth", 5.0)]);
        assert_eq!(eval_str("fixed(2 + warmth * 0.4, 2)", &e), "4.00");
        assert_eq!(eval_str("fixed(1 / 3, 3)", &e), "0.333");
        assert_eq!(eval_str("round(120 * 0.55)", &e), "66");
        // Negative zero prints unsigned.
        assert_eq!(eval_str("fixed(-0.0, 2)", &e), "0.00");
    }

    #[test]
    fn functions() {
        let e = env(&[]);
        assert_eq!(eval_str("min(3, 4)", &e), "3");
        assert_eq!(eval_str("max(3, 4)", &e), "4");
        assert_eq!(eval_str("clamp(9, 0, 5)", &e), "5");
        assert_eq!(eval_str("if(1, 10, 20)", &e), "10");
        assert_eq!(eval_str("if(0, 10, 20)", &e), "20");
        assert_eq!(eval_str("abs(-2)", &e), "2");
        assert_eq!(eval_str("floor(2.7)", &e), "2");
        assert_eq!(eval_str("ceil(2.1)", &e), "3");
        assert_eq!(eval_str("sqrt(9)", &e), "3");
        assert_eq!(eval_str("pow(2, 3)", &e), "8");
    }

    #[test]
    fn unknown_function_is_an_error() {
        let e = env(&[]);
        let parsed = parse("nope(1)").unwrap();
        assert!(eval(&parsed, &e).is_err());
    }

    #[test]
    fn comparison_yields_zero_or_one() {
        let e = env(&[("size", 55.0)]);
        assert_eq!(eval_str("size > 50", &e), "1");
        assert_eq!(eval_str("size < 50", &e), "0");
        assert_eq!(eval_str("size == 55", &e), "1");
        assert_eq!(eval_str("size != 55", &e), "0");
    }
}
