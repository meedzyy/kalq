use crate::{Error, Result};
/// Tiny arithmetic model language.
#[derive(Debug)]
pub enum Ast {
    Num(f64),
    Var(usize),
    Neg(Box<Ast>),
    Bin(char, Box<Ast>, Box<Ast>),
    Call(String, Vec<Ast>),
}

impl Ast {
    pub fn eval(&self, v: &[f64]) -> f64 {
        match self {
            Ast::Num(n) => *n,
            Ast::Var(i) => v[*i],
            Ast::Neg(a) => -a.eval(v),
            Ast::Bin(op, a, b) => {
                let (x, y) = (a.eval(v), b.eval(v));
                match op {
                    '+' => x + y,
                    '-' => x - y,
                    '*' => x * y,
                    '/' => x / y,
                    _ => x.powf(y),
                }
            }
            Ast::Call(f, args) => {
                let a = args[0].eval(v);
                match f.as_str() {
                    "max" => args
                        .iter()
                        .map(|a| a.eval(v))
                        .fold(f64::NEG_INFINITY, f64::max),
                    "min" => args.iter().map(|a| a.eval(v)).fold(f64::INFINITY, f64::min),
                    "abs" => a.abs(),
                    "sqrt" => a.sqrt(),
                    "exp" => a.exp(),
                    "ln" | "log" => a.ln(),
                    "sin" => a.sin(),
                    "cos" => a.cos(),
                    "pow" => a.powf(args[1].eval(v)),
                    _ => f64::NAN,
                }
            }
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    names: &'a [String],
    depth: usize,
}

const MAX_MODEL_LEN: usize = 2000;
const MAX_MODEL_DEPTH: usize = 64;

impl Parser<'_> {
    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_MODEL_DEPTH {
            return Err(Error::Invalid(format!(
                "model is nested too deeply (max {MAX_MODEL_DEPTH})"
            )));
        }
        Ok(())
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn expr(&mut self) -> Result<Ast> {
        self.enter()?;
        let r = self.expr_inner();
        self.depth -= 1;
        r
    }
    fn expr_inner(&mut self) -> Result<Ast> {
        let mut l = self.term()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            l = Ast::Bin(c as char, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn term(&mut self) -> Result<Ast> {
        let mut l = self.unary()?;
        while let Some(c @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let r = self.unary()?;
            l = Ast::Bin(c as char, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Ast> {
        self.enter()?;
        let r = if self.peek() == Some(b'-') {
            self.i += 1;
            self.unary().map(|a| Ast::Neg(Box::new(a)))
        } else {
            self.power()
        };
        self.depth -= 1;
        r
    }
    fn power(&mut self) -> Result<Ast> {
        let base = self.atom()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let e = self.unary()?;
            return Ok(Ast::Bin('^', Box::new(base), Box::new(e)));
        }
        Ok(base)
    }
    fn atom(&mut self) -> Result<Ast> {
        match self.peek() {
            Some(b'(') => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(b')')?;
                Ok(e)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let st = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_digit()
                        || matches!(self.s[self.i], b'.' | b'e' | b'E')
                        || (matches!(self.s[self.i], b'+' | b'-')
                            && matches!(self.s[self.i - 1], b'e' | b'E')))
                {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[st..self.i]).unwrap();
                t.parse::<f64>()
                    .map(Ast::Num)
                    .map_err(|_| Error::Invalid(format!("bad number '{t}' in model")))
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let st = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_')
                {
                    self.i += 1;
                }
                let id = std::str::from_utf8(&self.s[st..self.i])
                    .unwrap()
                    .to_string();
                if self.peek() == Some(b'(') {
                    self.i += 1;
                    let mut args = vec![];
                    if self.peek() != Some(b')') {
                        loop {
                            args.push(self.expr()?);
                            if self.peek() == Some(b',') {
                                self.i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(b')')?;
                    let f = id.to_ascii_lowercase();
                    let ok = match f.as_str() {
                        "max" | "min" => !args.is_empty(),
                        "abs" | "sqrt" | "exp" | "ln" | "log" | "sin" | "cos" => args.len() == 1,
                        "pow" => args.len() == 2,
                        _ => {
                            return Err(Error::Invalid(format!("unknown function '{id}' in model")))
                        }
                    };
                    if !ok {
                        return Err(Error::Invalid(format!("wrong argument count for {id}()")));
                    }
                    return Ok(Ast::Call(f, args));
                }
                self.names
                    .iter()
                    .position(|n| *n == id)
                    .map(Ast::Var)
                    .ok_or_else(|| {
                        Error::Invalid(format!("model refers to unknown variable '{id}'"))
                    })
            }
            _ => Err(Error::Invalid(format!(
                "unexpected input in model at position {}",
                self.i
            ))),
        }
    }
    fn expect(&mut self, c: u8) -> Result<()> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(Error::Invalid(format!("expected '{}' in model", c as char)))
        }
    }
}

pub fn parse_model(src: &str, names: &[String]) -> Result<Ast> {
    if src.len() > MAX_MODEL_LEN {
        return Err(Error::Invalid(format!(
            "model is too long (max {MAX_MODEL_LEN} characters)"
        )));
    }
    let mut p = Parser {
        s: src.as_bytes(),
        i: 0,
        names,
        depth: 0,
    };
    let a = p.expr()?;
    if p.peek().is_some() {
        return Err(Error::Invalid(format!(
            "unexpected trailing input in model at position {}",
            p.i
        )));
    }
    Ok(a)
}
