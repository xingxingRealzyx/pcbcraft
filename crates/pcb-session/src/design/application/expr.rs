//! Deliberately small expression grammar. No calls into the OS or scripting runtime.
use super::{Result, Vars};

struct Parser<'a> {
    rest: &'a str,
    vars: &'a Vars,
}

pub(super) fn eval(source: &str, vars: &Vars) -> Result<f64> {
    if source.is_empty() || !source.is_ascii() || source.len() > 512 {
        return Err("公式需要 1 到 512 个 ASCII 字符".into());
    }
    let mut parser = Parser { rest: source, vars };
    let result = parser.sum(0)?;
    if !parser.rest.trim().is_empty() {
        return Err(format!("无法解析公式尾部 {}", parser.rest));
    }
    finite(result)
}

fn finite(x: f64) -> Result<f64> {
    x.is_finite()
        .then_some(x)
        .ok_or_else(|| "公式越界、除零或开方为负".into())
}

impl Parser<'_> {
    fn eat(&mut self, token: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(tail) = self.rest.strip_prefix(token) {
            self.rest = tail;
            true
        } else {
            false
        }
    }
    fn sum(&mut self, depth: u8) -> Result<f64> {
        let mut x = self.product(depth)?;
        loop {
            if self.eat('+') {
                x = finite(x + self.product(depth)?)?;
            } else if self.eat('-') {
                x = finite(x - self.product(depth)?)?;
            } else {
                return Ok(x);
            }
        }
    }
    fn product(&mut self, depth: u8) -> Result<f64> {
        let mut x = self.atom(depth)?;
        loop {
            if self.eat('*') {
                x = finite(x * self.atom(depth)?)?;
            } else if self.eat('/') {
                x = finite(x / self.atom(depth)?)?;
            } else {
                return Ok(x);
            }
        }
    }
    fn atom(&mut self, depth: u8) -> Result<f64> {
        if depth > 24 {
            return Err("公式嵌套过深".into());
        }
        let negative = self.eat('-');
        if !negative {
            self.eat('+');
        }
        self.rest = self.rest.trim_start();
        let s = self.rest;
        let mut x = if s.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let bytes = s.as_bytes();
            let n = bytes
                .iter()
                .enumerate()
                .take_while(|&(i, &c)| {
                    c.is_ascii_digit()
                        || matches!(c, b'.' | b'e' | b'E')
                        || (i > 0
                            && matches!(c, b'+' | b'-')
                            && matches!(bytes[i - 1], b'e' | b'E'))
                })
                .count();
            self.rest = &s[n..];
            s[..n].parse::<f64>().map_err(|_| "公式中的数值无效")?
        } else {
            let n = s
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count();
            let name = &s[..n];
            self.rest = &s[n..];
            if self.eat('(') {
                let a = self.sum(depth + 1)?;
                let value = match name {
                    "" => a,
                    "abs" => a.abs(),
                    "sqrt" => finite(a.sqrt())?,
                    "max" | "min" if self.eat(',') => {
                        let b = self.sum(depth + 1)?;
                        if name == "max" { a.max(b) } else { a.min(b) }
                    }
                    _ => return Err(format!("不支持的函数或参数 {name}")),
                };
                if !self.eat(')') {
                    return Err("公式缺少右括号".into());
                }
                value
            } else {
                *self
                    .vars
                    .get(name)
                    .ok_or_else(|| format!("未知参数或公式引用 {name}"))?
            }
        };
        if negative {
            x = -x;
        }
        finite(x)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[allow(clippy::float_cmp)]
    fn bounded_arithmetic_only() {
        let v = Vars::from([("vout".into(), 1.2)]);
        assert_eq!(eval("10e3 * (vout / 0.6 - 1)", &v).unwrap(), 10000.);
        assert_eq!(
            eval("min(4, max(abs(-2), sqrt(9)))+1e-3", &v).unwrap(),
            3.001
        );
        for x in [
            "exec(1)",
            "zero",
            "1/0",
            "sqrt(-1)",
            "1e309",
            "1 2",
            "min(3)",
            "(1",
            "NaN",
            "",
            &"(".repeat(40),
        ] {
            assert!(eval(x, &v).is_err(), "{x}");
        }
    }
}
