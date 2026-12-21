//! S 表达式解析。
//!
//! KiCad 的 `.kicad_pcb` / `.kicad_sch` 都是 S 表达式。这里只做**语法**，
//! 不掺任何 KiCad 语义 —— 语义在 `crate::kicad` 里。

use std::fmt;

/// 一个 S 表达式节点。
///
/// 区分 `Atom` 与 `Str` 是有意的：KiCad 里 `"F.Cu"` 和 `F.Cu` 都能出现，
/// 保留区别才能在写回时还原原始形式。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sexp {
    /// 裸原子，例如 `segment`、`0.25`、`*.Cu`。
    Atom(String),
    /// 引号字符串，例如 `"F.Cu"`。
    Str(String),
    /// 列表，例如 `(start 1 2)`。
    List(Vec<Sexp>),
}

impl Sexp {
    /// 取文本：原子或字符串都算。
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Sexp::Atom(s) | Sexp::Str(s) => Some(s),
            Sexp::List(_) => None,
        }
    }

    /// 取子元素列表。
    #[must_use]
    pub fn as_list(&self) -> Option<&[Sexp]> {
        match self {
            Sexp::List(v) => Some(v),
            _ => None,
        }
    }

    /// 列表头部的名字，例如 `(segment ...)` 的 `segment`。
    #[must_use]
    pub fn head(&self) -> Option<&str> {
        self.as_list()?.first()?.as_text()
    }

    /// 找第一个头部为 `name` 的子列表。
    #[must_use]
    pub fn child(&self, name: &str) -> Option<&[Sexp]> {
        self.as_list()?
            .iter()
            .find(|e| e.head() == Some(name))?
            .as_list()
    }

    /// 找**所有**头部为 `name` 的子列表。
    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [Sexp]> + 'a {
        self.as_list()
            .into_iter()
            .flatten()
            .filter(move |e| e.head() == Some(name))
            .filter_map(|e| e.as_list())
    }
}

/// 解析错误。
#[derive(Debug, PartialEq, Eq)]
pub struct SexpError {
    /// 出错的字节偏移。
    pub offset: usize,
    /// 可读原因。
    pub message: &'static str,
}

impl fmt::Display for SexpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (offset {})", self.message, self.offset)
    }
}

impl std::error::Error for SexpError {}

/// 允许的最大嵌套深度。
///
/// 递归下降没有上限时，一个几百 KB、深度十万的输入就能把进程栈打穿
/// （实测 abort）。`.kicad_pcb` 的真实嵌套不超过十层，256 足够宽松。
const MAX_DEPTH: usize = 256;

/// 解析整个输入，要求恰好一个顶层表达式。
///
/// # Errors
/// 括号不配对、字符串未闭合、嵌套过深、尾部有多余内容时返回 [`SexpError`]。
pub fn parse(src: &str) -> Result<Sexp, SexpError> {
    let mut p = Parser {
        b: src.as_bytes(),
        i: 0,
    };
    p.skip_ws();
    let node = p.parse_node(0)?;
    p.skip_ws();
    if p.i != p.b.len() {
        return Err(p.err("尾随内容"));
    }
    Ok(node)
}

/// An expression in the input buffer. Scalar ranges include their original quotes.
#[derive(Debug)]
pub struct Spanned {
    /// Original byte range, including both parentheses for lists.
    pub range: std::ops::Range<usize>,
    /// Decoded text for atoms and quoted strings.
    pub text: Option<String>,
    /// Direct children of a list, including its head.
    pub items: Vec<Spanned>,
}

impl Spanned {
    /// Text of a positional item.
    #[must_use]
    pub fn word(&self, index: usize) -> Option<&str> {
        self.items.get(index)?.text.as_deref()
    }

    /// First direct member with this list head.
    #[must_use]
    pub fn field(&self, head: &str) -> Option<&Self> {
        self.items.iter().find(|n| n.word(0) == Some(head))
    }
}

/// Index the original bytes for a lossless edit using the same scalar lexer as `parse`.
///
/// # Errors
/// Returns a parse error for invalid syntax or excessive nesting.
pub fn parse_spanned(src: &str) -> Result<Spanned, SexpError> {
    let mut p = Parser {
        b: src.as_bytes(),
        i: 0,
    };
    p.skip_ws();
    let node = p.spanned(0)?;
    p.skip_ws();
    if p.i != p.b.len() {
        return Err(p.err("尾随内容"));
    }
    Ok(node)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn spanned(&mut self, depth: usize) -> Result<Spanned, SexpError> {
        if depth > MAX_DEPTH {
            return Err(self.err("嵌套过深"));
        }
        let start = self.i;
        let mut items = Vec::new();
        let text = if self.b.get(start) == Some(&b'(') {
            self.i += 1;
            loop {
                self.skip_ws();
                match self.b.get(self.i) {
                    Some(b')') => {
                        self.i += 1;
                        break;
                    }
                    None => return Err(self.err("括号未闭合")),
                    _ => items.push(self.spanned(depth + 1)?),
                }
            }
            None
        } else {
            match self.parse_node(depth)? {
                Sexp::Atom(s) | Sexp::Str(s) => Some(s),
                Sexp::List(_) => unreachable!(),
            }
        };
        Ok(Spanned {
            range: start..self.i,
            text,
            items,
        })
    }

    fn err(&self, message: &'static str) -> SexpError {
        SexpError {
            offset: self.i,
            message,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\r' | b'\n' => self.i += 1,
                _ => break,
            }
        }
    }

    fn parse_node(&mut self, depth: usize) -> Result<Sexp, SexpError> {
        if depth > MAX_DEPTH {
            return Err(self.err("嵌套过深"));
        }
        match self.b.get(self.i) {
            Some(b'(') => self.parse_list(depth),
            Some(b'"') => self.parse_str(),
            Some(_) => self.parse_atom(),
            None => Err(self.err("意外的输入结束")),
        }
    }

    fn parse_list(&mut self, depth: usize) -> Result<Sexp, SexpError> {
        self.i += 1; // '('
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b')') => {
                    self.i += 1;
                    return Ok(Sexp::List(items));
                }
                None => return Err(self.err("括号未闭合")),
                Some(_) => items.push(self.parse_node(depth + 1)?),
            }
        }
    }

    fn parse_str(&mut self) -> Result<Sexp, SexpError> {
        self.i += 1; // '"'
        // 按字节收集再整体转 UTF-8：逐字节 `as char` 会把多字节字符拆坏
        let mut out: Vec<u8> = Vec::new();
        loop {
            match self.b.get(self.i) {
                Some(b'"') => {
                    self.i += 1;
                    let s = String::from_utf8(out).map_err(|_| self.err("字符串不是合法 UTF-8"))?;
                    return Ok(Sexp::Str(s));
                }
                Some(b'\\') => {
                    self.i += 1;
                    match self.b.get(self.i) {
                        Some(b'"') => {
                            out.push(b'"');
                            self.i += 1;
                        }
                        Some(b'\\') => {
                            out.push(b'\\');
                            self.i += 1;
                        }
                        Some(b'n') => {
                            out.push(b'\n');
                            self.i += 1;
                        }
                        Some(b't') => {
                            out.push(b'\t');
                            self.i += 1;
                        }
                        Some(_) => {
                            // 未识别的转义：原样保留反斜杠
                            out.push(b'\\');
                        }
                        None => return Err(self.err("字符串未闭合")),
                    }
                }
                Some(c) => {
                    out.push(*c);
                    self.i += 1;
                }
                None => return Err(self.err("字符串未闭合")),
            }
        }
    }

    fn parse_atom(&mut self) -> Result<Sexp, SexpError> {
        let start = self.i;
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')' | b'"' => break,
                _ => self.i += 1,
            }
        }
        if self.i == start {
            return Err(self.err("空原子"));
        }
        // SAFETY 不做：直接用 from_utf8_lossy 的代价可接受，且输入本就要求是 UTF-8
        let s = String::from_utf8(self.b[start..self.i].to_vec())
            .map_err(|_| self.err("原子不是合法 UTF-8"))?;
        Ok(Sexp::Atom(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_atom() {
        assert_eq!(parse("abc").unwrap(), Sexp::Atom("abc".into()));
    }

    #[test]
    fn parses_quoted_string_with_escapes() {
        assert_eq!(parse(r#""a\"b\\c""#).unwrap(), Sexp::Str(r#"a"b\c"#.into()));
    }

    #[test]
    fn parses_nested_list() {
        let got = parse("(a (b 1) (c \"x\"))").unwrap();
        let list = got.as_list().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(got.head(), Some("a"));
        assert_eq!(got.child("b").unwrap()[1].as_text(), Some("1"));
        assert_eq!(got.child("c").unwrap()[1], Sexp::Str("x".into()));
    }

    #[test]
    fn skips_whitespace_including_newlines_and_tabs() {
        let got = parse("(\n\tsegment\n\t\t(start 1 2)\n)").unwrap();
        assert_eq!(got.head(), Some("segment"));
    }

    #[test]
    fn rejects_unbalanced_parens() {
        assert!(parse("(a (b)").is_err());
        assert!(parse("(a))").is_err());
    }

    #[test]
    fn rejects_unterminated_string() {
        assert!(parse(r#"(a "unterminated)"#).is_err());
    }

    #[test]
    fn atoms_keep_special_chars() {
        let got = parse(r#"(layers "*.Cu" "*.Mask")"#).unwrap();
        let list = got.as_list().unwrap();
        assert_eq!(list[1], Sexp::Str("*.Cu".into()));
    }

    #[test]
    fn children_filters_by_head() {
        let got = parse("(l (a 1) (b 2) (a 3))").unwrap();
        let all: Vec<_> = got.children("a").collect();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1][1].as_text(), Some("3"));
    }

    /// 深度攻击不能打穿进程栈：超限必须是 Err，不是 abort。
    #[test]
    fn rejects_excessive_nesting() {
        let deep = format!("{}x{}", "(a ".repeat(10_000), ")".repeat(10_000));
        let err = parse(&deep).unwrap_err();
        assert_eq!(err.message, "嵌套过深");
    }

    #[test]
    fn accepts_realistic_nesting() {
        let nested = format!("{}1{}", "(a ".repeat(64), ")".repeat(64));
        assert!(parse(&nested).is_ok());
    }

    #[test]
    fn handles_utf8_in_strings() {
        // 顶层就是 descr 本身，所以取它的第 2 个元素，而不是 child("descr")
        let got = parse(r#"(descr "电解电容")"#).unwrap();
        let items = got.as_list().unwrap();
        assert_eq!(items[1].as_text(), Some("电解电容"));
    }
}
