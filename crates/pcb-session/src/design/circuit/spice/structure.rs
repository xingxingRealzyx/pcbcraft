//! Static, bounded checks shared by preflight and reviewed library resolution.
//! The solver still validates primitive parameters and numerical behaviour.
use super::{BTreeMap, BTreeSet, Serialize, identifier};

#[derive(Debug, Clone, Copy, Serialize)]
pub(in crate::design::circuit) struct Issue {
    pub(super) line: usize,
    pub(super) code: &'static str,
}

type Check<T> = std::result::Result<T, Issue>;
fn issue(line: usize, code: &'static str) -> Issue {
    Issue { line, code }
}

#[derive(Default)]
struct Definition {
    line: usize,
    pins: Vec<String>,
    names: BTreeSet<String>,
    models: BTreeMap<String, u8>,
    statements: Vec<Statement>,
}

struct Statement {
    line: usize,
    name: String,
    call: Option<String>,
    nodes: Vec<String>,
    model: Option<String>,
    literal_bytes: usize,
}

// CircuitCraft tokenizes punctuation separately before writing the expanded deck.
fn token_bytes(words: &[&str]) -> usize {
    words
        .iter()
        .map(|word| {
            let mut size = word.len();
            let mut literal = false;
            for byte in word.bytes() {
                let delimiter = b"(),=".contains(&byte);
                if delimiter || !literal {
                    size += 1;
                }
                literal = !delimiter;
            }
            size
        })
        .sum()
}

fn scalar(word: &str, positive: bool) -> bool {
    let split = word
        .find(|c: char| !c.is_ascii_digit() && !"+-.eE".contains(c))
        .unwrap_or(word.len());
    let (value, suffix) = word.split_at(split);
    let scale = match suffix.to_ascii_lowercase().as_str() {
        "" => 1.,
        "t" => 1e12,
        "g" => 1e9,
        "meg" => 1e6,
        "k" => 1e3,
        "m" => 1e-3,
        "u" => 1e-6,
        "n" => 1e-9,
        "p" => 1e-12,
        "f" => 1e-15,
        _ => return false,
    };
    let Ok(number) = value.parse::<f64>() else {
        return false;
    };
    let scaled = number * scale;
    scaled.is_finite()
        && (!positive || scaled > 0.)
        && (scaled != 0.
            || !value
                .split(['e', 'E'])
                .next()
                .unwrap()
                .bytes()
                .any(|b| matches!(b, b'1'..=b'9')))
}

// Tokenize parameter punctuation even when the supplier omits spaces.
// The engine owns the allowed parameter names, ranges and model equations.
fn parameters(text: &str) -> bool {
    let mut keys = BTreeSet::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some((name, tail)) = rest.split_once('=') else {
            return false;
        };
        let key = name.trim().to_ascii_lowercase();
        if !identifier(&key) || !keys.insert(key) {
            return false;
        }
        let tail = tail.trim_start();
        let end = tail
            .find(|c: char| c.is_whitespace() || c == ',')
            .unwrap_or(tail.len());
        if !scalar(&tail[..end], false) {
            return false;
        }
        rest = tail[end..].trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after.trim_start();
            if rest.is_empty() {
                return false;
            }
        }
    }
    true
}

fn model_kind(words: &[&str]) -> Option<u8> {
    let declaration = words.get(2..)?.join(" ");
    let kind = if let Some((kind, body)) = declaration.split_once('(') {
        if !parameters(body.strip_suffix(')')?) {
            return None;
        }
        kind.trim()
    } else {
        declaration.as_str()
    };
    match kind.to_ascii_lowercase().as_str() {
        "d" => Some(b'd'),
        "npn" | "pnp" => Some(b'q'),
        "nmos" | "pmos" => Some(b'm'),
        "opamp" => Some(b'a'),
        _ => None,
    }
}

impl Definition {
    fn push(&mut self, no: usize, w: &[&str]) -> Check<()> {
        let name = w[0];
        if name.eq_ignore_ascii_case(".model") {
            let target = model_kind(w).ok_or(issue(no, "model"))?;
            if !identifier(w[1])
                || self
                    .models
                    .insert(w[1].to_ascii_lowercase(), target)
                    .is_some()
            {
                return Err(issue(no, "model"));
            }
            self.statements.push(Statement {
                line: no,
                name: ".model".into(),
                call: None,
                nodes: vec![],
                model: None,
                literal_bytes: token_bytes(w),
            });
            return Ok(());
        }
        let prefix = name.as_bytes()[0].to_ascii_lowercase();
        let terminals = match prefix {
            b'x' => 1,
            b'r' | b'l' | b'c' | b'd' => 2,
            b'q' => 3,
            b'm' | b'e' => 4,
            b'a' => 5,
            _ => return Err(issue(no, "forbidden")),
        };
        if !identifier(name) || !self.names.insert(name.to_ascii_lowercase()) {
            return Err(issue(no, "identifier"));
        }
        let call = if prefix == b'x' {
            if w.iter()
                .any(|t| t.eq_ignore_ascii_case("params:") || t.contains('='))
            {
                return Err(issue(no, "call_parameters"));
            }
            if w.len() < 3 || w.len() > 258 || !w[1..].iter().all(|s| identifier(s)) {
                return Err(issue(no, "call"));
            }
            Some(w.last().unwrap().to_ascii_lowercase())
        } else {
            if w.len() < terminals + 2
                || !w[1..=terminals].iter().all(|s| identifier(s))
                || (prefix != b'm' && w.len() != terminals + 2)
                || (prefix == b'm'
                    && (!w[3].eq_ignore_ascii_case(w[4]) || !parameters(&w[6..].join(" "))))
                || (prefix == b'a' && w[4].eq_ignore_ascii_case(w[5]))
                || (matches!(prefix, b'r' | b'c' | b'l' | b'e')
                    && !scalar(w[terminals + 1], prefix != b'e'))
                || w.iter().any(|s| s.contains(['{', '}']))
            {
                return Err(issue(no, "primitive"));
            }
            None
        };
        let count = if call.is_some() {
            w.len() - 2
        } else {
            terminals
        };
        let model = matches!(prefix, b'd' | b'q' | b'm' | b'a')
            .then(|| w[terminals + 1].to_ascii_lowercase());
        self.statements.push(Statement {
            line: no,
            name: name.to_owned(),
            call,
            model,
            nodes: w[1..=count]
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            literal_bytes: name.len() + 3 + token_bytes(&w[count + 1..]),
        });
        Ok(())
    }
}

type Defs = BTreeMap<String, Definition>;
#[derive(Default)]
struct Walk {
    active: BTreeSet<String>,
    visited: BTreeSet<String>,
    visits: usize,
    bytes: usize,
    bindings: usize,
    noise: Vec<String>,
}

impl Walk {
    // A single instance
    // uses the representative root label X1 and generated nets S1, N1, etc.
    fn visit(
        &mut self,
        defs: &Defs,
        key: &str,
        path: &str,
        no: usize,
        pins: &BTreeMap<&str, String>,
    ) -> Check<()> {
        let prefix_len = 3 + path.len();
        if self.active.len() >= 32 || prefix_len > 1024 {
            return Err(issue(no, "limit"));
        }
        if !self.active.insert(key.to_owned()) {
            return Err(issue(no, "recursion"));
        }
        self.visited.insert(key.to_owned());
        let def = &defs[key];
        if def.statements.iter().all(|s| s.name == ".model") {
            return Err(issue(def.line, "empty"));
        }
        let expand = |node: &str| {
            if node == "0" {
                return "0".to_owned();
            }
            pins.get(node)
                .cloned()
                .unwrap_or_else(|| format!("X1:{path}{node}"))
        };
        for item in &def.statements {
            self.visits += 1;
            // Include the root call, analysis directive and end marker.
            if self.visits + 3 > 32_768 {
                return Err(issue(item.line, "limit"));
            }
            let kind = item.name.as_bytes()[0].to_ascii_lowercase();
            if let Some(child) = &item.call {
                let target = defs.get(child).ok_or(issue(item.line, "unknown_call"))?;
                if target.pins.len() != item.nodes.len() {
                    return Err(issue(item.line, "arity"));
                }
                let mut child_pins = BTreeMap::new();
                for (formal, actual) in target.pins.iter().zip(&item.nodes) {
                    let bound = expand(actual);
                    self.bindings += formal.len() + bound.len();
                    if self.bindings > 4 * 1024 * 1024 {
                        return Err(issue(item.line, "limit"));
                    }
                    child_pins.insert(formal.as_str(), bound);
                }
                self.visit(
                    defs,
                    child,
                    &format!("{path}{}:", item.name),
                    item.line,
                    &child_pins,
                )?;
                continue;
            }
            if kind == b'a' && expand(&item.nodes[3]) == expand(&item.nodes[4]) {
                return Err(issue(item.line, "primitive"));
            }
            if let Some(model) = &item.model {
                if def.models.get(model) != Some(&kind) {
                    return Err(issue(item.line, "model"));
                }
                self.bytes += prefix_len;
            }
            self.bytes += item.literal_bytes + prefix_len;
            self.bytes += item
                .nodes
                .iter()
                .map(|n| 1 + expand(n).len())
                .sum::<usize>();
            if self.bytes > 2 * 1024 * 1024 {
                return Err(issue(item.line, "limit"));
            }
            if matches!(kind, b'r' | b'q' | b'm' | b'd' | b'a') {
                self.noise.push(format!("{path}{}", item.name));
            }
        }
        self.active.remove(key);
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::design::circuit) struct Inspection {
    pub entry: String,
    pub ports: Vec<String>,
    pub count: usize,
    pub problem: Option<Issue>,
    pub(super) normalized: String,
    pub(super) definitions: Vec<String>,
    pub(super) noise: Vec<String>,
    pub(super) visits: usize,
    pub(super) bytes: usize,
    pub(super) bindings: usize,
}

fn parse(lines: &[(usize, String)], out: &mut Inspection) -> Check<()> {
    let mut defs = Defs::new();
    let mut current = None::<String>;
    for (no, s) in lines {
        let n = *no;
        let w = s.split_whitespace().collect::<Vec<_>>();
        match w[0].to_ascii_lowercase().as_str() {
            ".subckt" => {
                if current.is_some() || !(3..=258).contains(&w.len()) || !identifier(w[1]) {
                    return Err(issue(n, "header"));
                }
                let mut pins = BTreeSet::new();
                if w[2..]
                    .iter()
                    .any(|p| !identifier(p) || *p == "0" || !pins.insert(p.to_ascii_lowercase()))
                {
                    return Err(issue(n, "header"));
                }
                let key = w[1].to_ascii_lowercase();
                if defs
                    .insert(
                        key.clone(),
                        Definition {
                            line: n,
                            pins: w[2..].iter().map(|s| s.to_ascii_lowercase()).collect(),
                            ..Default::default()
                        },
                    )
                    .is_some()
                {
                    return Err(issue(n, "duplicate"));
                }
                current = Some(key);
            }
            ".ends" => {
                let key = current.take().ok_or(issue(n, "end"))?;
                if w.len() > 2 || w.get(1).is_some_and(|v| !v.eq_ignore_ascii_case(&key)) {
                    return Err(issue(n, "end"));
                }
            }
            _ => {
                let key = current.as_ref().ok_or(issue(n, "forbidden"))?;
                defs.get_mut(key).unwrap().push(n, &w)?;
            }
        }
        out.normalized.push_str(s);
        out.normalized.push('\n');
    }
    if let Some(key) = current {
        return Err(issue(defs[&key].line, "end"));
    }
    let root = out.entry.to_ascii_lowercase();
    let entry = defs.get(&root).ok_or(issue(1, "entry"))?;
    let mut walk = Walk::default();
    let pins = entry
        .pins
        .iter()
        .enumerate()
        .map(|(index, pin)| (pin.as_str(), format!("N{}", index + 1)))
        .collect();
    walk.visit(&defs, &root, "", entry.line, &pins)?;
    out.visits = walk.visits;
    out.bytes = walk.bytes;
    out.bindings = walk.bindings;
    if let Some((_, unused)) = defs.iter().find(|(k, _)| !walk.visited.contains(*k)) {
        return Err(issue(unused.line, "unused"));
    }
    out.noise = walk.noise;
    out.definitions = defs.into_keys().collect();
    Ok(())
}

pub(in crate::design::circuit) fn inspect(body: &str, entry: &str) -> Inspection {
    let mut out = Inspection {
        entry: entry.to_owned(),
        ..Inspection::default()
    };
    let mut lines = Vec::<(usize, String)>::new();
    for (i, raw) in body.trim_start_matches('\u{feff}').lines().enumerate() {
        let s = raw.trim();
        if s.is_empty() || s.starts_with('*') {
            continue;
        }
        if let Some(rest) = s.strip_prefix('+') {
            let Some((_, line)) = lines.last_mut() else {
                out.problem = Some(issue(i + 1, "continuation"));
                return out;
            };
            line.push(' ');
            line.push_str(rest.trim());
        } else {
            if lines.len() >= 32_768 {
                out.problem = Some(issue(i + 1, "limit"));
                return out;
            }
            lines.push((i + 1, s.to_owned()));
        }
    }
    let mut seen_entry = false;
    for (n, line) in &lines {
        let mut w = line.split_whitespace();
        if !w.next().is_some_and(|v| v.eq_ignore_ascii_case(".subckt")) {
            continue;
        }
        out.count += 1;
        let Some(name) = w.next() else {
            continue;
        };
        if out.entry.is_empty() {
            name.clone_into(&mut out.entry);
        }
        if out.entry.eq_ignore_ascii_case(name) {
            if seen_entry {
                out.problem.get_or_insert(issue(*n, "duplicate"));
                out.ports.clear();
                continue;
            }
            seen_entry = true;
            out.ports = w.take(257).map(str::to_owned).collect();
        }
    }
    if out.problem.is_none() {
        out.problem = parse(&lines, &mut out).err();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::inspect;
    use std::fmt::Write;
    const SOURCE: &str = "* demo\n.subckt Child A B\nRone A B 1k\n.ends\n.subckt Top I\n+ O\nXa I O Child\nXb O I Child\n.ends Top";
    #[test]
    fn closed_graph_preserves_hierarchical_noise_paths() {
        let v = inspect(SOURCE, "TOP");
        assert!(v.problem.is_none());
        assert_eq!(v.noise, ["Xa:Rone", "Xb:Rone"]);
        assert_eq!(v.ports, ["I", "O"]);
        assert!(!v.normalized.contains("\n+"));
        for (replacement, expected) in [
            ("Xa I O Top", "recursion"),
            ("Xa I O Unknown", "unknown_call"),
            ("Xa I Child", "arity"),
            ("Xa I O Child PARAMS: R=1k", "call_parameters"),
            ("Xa I O Child\n.include /tmp/missing", "forbidden"),
            ("Xa I O Child\nxA O I child", "identifier"),
        ] {
            let bad = inspect(&SOURCE.replace("Xa I O Child", replacement), "Top");
            assert_eq!(bad.problem.unwrap().code, expected);
        }
        assert_eq!(inspect(SOURCE, "child").problem.unwrap().code, "unused");
    }

    #[test]
    fn local_models_are_typed_and_can_be_declared_after_use() {
        let check =
            |part: &str| inspect(&format!(".subckt Test a b\n{part}\n.ends"), "test").problem;
        assert!(check("D1 a b local\n.model local D(IS=1e-12)").is_none());
        assert!(check("R1 a value 10k\nR2 value b 1").is_none());
        for bad in [
            "D1 a b missing",
            "D1 a b local\n.model local npn",
            "M1 a b b a n\n.model n nmos",
            "R1 a b bad",
            "R1 a b 1k 2k",
            "R1 a b 1k\n.model local SCR",
        ] {
            assert!(check(bad).is_some(), "{bad}");
        }
    }
    #[test]
    fn aliases_declared_ports_and_duplicate_entries() {
        let nested = ".subckt top a b\nX1 a b a b b amp\n.ends\n.subckt amp out ps ms hi lo\nA1 out ps ms hi lo oa\n.model oa OPAMP\n.ends";
        assert_eq!(inspect(nested, "top").problem.unwrap().code, "primitive");
        assert_eq!(
            inspect(&nested.replace("oa OPAMP", "oa OPAMP(AOL=10"), "top")
                .problem
                .unwrap()
                .code,
            "model"
        );
        let duplicate = inspect(&format!("{nested}\n{nested}"), "top");
        assert_eq!(duplicate.count, 4);
        assert!(duplicate.ports.is_empty());
        assert_eq!(duplicate.problem.unwrap().code, "duplicate");
        let node = ".subckt test a b\nR1 a vv[0] 10\nR2 vv[0] b 10\n.ends";
        assert!(inspect(node, "test").problem.is_none());
        assert!(
            inspect(&node.replace("vv[0]", "VDD/A"), "test")
                .problem
                .is_none()
        );
    }

    #[test]
    fn bound_repeated_models_bytes_and_pin_bindings() {
        let expand = |leaf: &str, n: usize| {
            let mut body = format!(".subckt S0 a b\n{leaf}\n.ends\n");
            for i in 1..=n {
                let prev = i - 1;
                writeln!(
                    body,
                    ".subckt S{i} a b\nXA a b S{prev}\nXB a b S{prev}\n.ends"
                )
                .unwrap();
            }
            assert_eq!(
                inspect(&body, &format!("S{n}")).problem.unwrap().code,
                "limit"
            );
        };
        let mut models = String::from("R1 a b 1");
        for i in 0..40 {
            write!(models, "\n.model f{i} D").unwrap();
        }
        expand(&models, 10);
        expand("R1 a b 1\nR2 a b 1", 13);
        let names = (0..6)
            .map(|i| format!("R{i}{} a b 1", "x".repeat(85)))
            .collect::<Vec<_>>();
        expand(&names.join("\n"), 12);
        let formal = (0..250)
            .map(|i| format!("long_pin_number__{i}"))
            .collect::<Vec<_>>();
        expand(
            &format!(
                "X1 {} wide\n.ends\n.subckt wide {}\nR1 long_pin_number__0 0 1",
                "a ".repeat(250),
                formal.join(" ")
            ),
            10,
        );
    }

    #[test]
    fn bounded_expansion_and_original_line_numbers() {
        let mut body = ".subckt S0 I O\nR1 I O 1\n.ends\n".to_owned();
        for n in 1..20 {
            let prev = n - 1;
            write!(
                body,
                ".subckt S{n} I O\nXA I O S{prev}\nXB I O S{prev}\n.ends\n"
            )
            .unwrap();
        }
        assert_eq!(inspect(&body, "S19").problem.unwrap().code, "limit");
        let v = inspect(
            &SOURCE.replace("Xa I O Child", "Xa I O Child PARAMS:\n+ R=1"),
            "top",
        );
        assert_eq!(v.problem.unwrap().line, 7);
        assert_eq!(v.count, 2);
    }
}
