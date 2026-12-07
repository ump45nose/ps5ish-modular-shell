//! Bounded Valve key/value parser; strict mode is used for manifests.
use std::collections::BTreeMap;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Object(BTreeMap<String, Value>),
}
impl Value {
    pub fn object(&self) -> Option<&BTreeMap<String, Value>> {
        if let Self::Object(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn text(&self) -> Option<&str> {
        if let Self::Text(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.object()?.get(&key.to_lowercase())
    }
    pub fn string(&self, key: &str) -> Option<&str> {
        self.get(key)?.text()
    }
}
#[derive(Debug)]
enum Token {
    Word(String),
    Open,
    Close,
}
fn tokens(input: &str) -> Result<Vec<Token>, String> {
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut result = Vec::new();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                for x in chars.by_ref() {
                    if x == '\n' {
                        break;
                    }
                }
            }
            '{' => result.push(Token::Open),
            '}' => result.push(Token::Close),
            '"' => {
                let mut s = String::new();
                let mut closed = false;
                while let Some(x) = chars.next() {
                    match x {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.next() {
                            Some('"') => s.push('"'),
                            Some('\\') => s.push('\\'),
                            Some(other) => {
                                s.push('\\');
                                s.push(other);
                            }
                            None => return Err("Incomplete escape".into()),
                        },
                        _ => s.push(x),
                    }
                }
                if !closed {
                    return Err("Unterminated string".into());
                }
                result.push(Token::Word(s));
            }
            _ => {
                let mut s = String::from(c);
                while let Some(x) = chars.peek() {
                    if x.is_whitespace() || *x == '{' || *x == '}' {
                        break;
                    }
                    s.push(*x);
                    chars.next();
                }
                result.push(Token::Word(s));
            }
        }
        if result.len() > 200_000 {
            return Err("VDF token limit exceeded".into());
        }
    }
    Ok(result)
}
fn object(
    tokens: &[Token],
    pos: &mut usize,
    nested: bool,
    depth: usize,
) -> Result<BTreeMap<String, Value>, String> {
    if depth > 64 {
        return Err("VDF nesting limit exceeded".into());
    }
    let mut result = BTreeMap::new();
    while *pos < tokens.len() {
        if matches!(tokens[*pos], Token::Close) {
            if !nested {
                return Err("Unexpected closing brace".into());
            }
            *pos += 1;
            return Ok(result);
        }
        let Token::Word(key) = &tokens[*pos] else {
            return Err("Expected key".into());
        };
        *pos += 1;
        let value = match tokens.get(*pos) {
            Some(Token::Word(value)) => {
                *pos += 1;
                Value::Text(value.clone())
            }
            Some(Token::Open) => {
                *pos += 1;
                Value::Object(object(tokens, pos, true, depth + 1)?)
            }
            _ => return Err("Expected value".into()),
        };
        result.insert(key.to_lowercase(), value);
    }
    if nested {
        Err("Missing closing brace".into())
    } else {
        Ok(result)
    }
}
pub fn parse(input: &str) -> Result<Value, String> {
    let t = tokens(input)?;
    let mut pos = 0;
    Ok(Value::Object(object(&t, &mut pos, false, 0)?))
}
/// Salvage only complete top-level key/value pairs, never silently mark the scan complete.
pub fn parse_lenient(input: &str) -> (Value, Option<String>) {
    match parse(input) {
        Ok(v) => (v, None),
        Err(e) => {
            // A missing final brace is common in interrupted libraryfolders writes.
            for suffix in ["}", "}}"] {
                if let Ok(v) = parse(&format!("{input}{suffix}")) {
                    return (v, Some(e));
                }
            }
            (Value::Object(BTreeMap::new()), Some(e))
        }
    }
}
