use crate::OmmlError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Command(String),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Caret,
    Underscore,
    Ampersand,
    NewRow, // \\
    Space,  // Preserved for \text{...} and ignored in normal math mode
    Char(char),
}

pub fn tokenize(input: &str) -> Result<Vec<Token>, OmmlError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let is_multiline = input.contains('\n');
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        match ch {
            ' ' | '\t' | '\r' | '\n' | '\u{00A0}' | '\u{3000}' => {
                // Collapse consecutive whitespace into a single Space token
                if !matches!(tokens.last(), Some(Token::Space)) {
                    tokens.push(Token::Space);
                }
                i += 1;
            }
            // Strip unescaped LaTeX `%` line comments in multi-line formulas (escaped `\%` is handled under `'\\'`)
            '%' if is_multiline => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '{' => {
                tokens.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                tokens.push(Token::RBrace);
                i += 1;
            }
            '[' => {
                tokens.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                tokens.push(Token::RBracket);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            '_' => {
                tokens.push(Token::Underscore);
                i += 1;
            }
            '&' => {
                tokens.push(Token::Ampersand);
                i += 1;
            }
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    return Err(OmmlError::SyntaxError("trailing backslash".to_string()));
                }
                if chars[i] == '\\' {
                    i += 1;
                    // Support AMS/RevTeX `\\*` (no-pagebreak line break) without leaking `*`
                    if chars.get(i) == Some(&'*') {
                        i += 1;
                    }
                    tokens.push(Token::NewRow);
                } else if chars[i].is_ascii_alphabetic() {
                    let start = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let cmd: String = chars[start..i].iter().collect();
                    tokens.push(Token::Command(cmd));
                } else {
                    // Single-character escaped symbol like \{, \}, \|, \, \; \! \%
                    let sym = chars[i].to_string();
                    tokens.push(Token::Command(sym));
                    i += 1;
                }
            }
            other => {
                tokens.push(Token::Char(other));
                i += 1;
            }
        }
    }

    Ok(tokens)
}
