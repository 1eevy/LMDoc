use crate::OmmlError;
use crate::lexer::Token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStyle {
    MathItalic,
    Plain,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopedFont {
    Plain,
    Bold,
    Italic,
    Calligraphic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixAlign {
    Center,
    Left,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MathNode {
    Run {
        text: String,
        style: RunStyle,
    },
    Group(Vec<MathNode>),
    BorderBox(Vec<MathNode>),
    Frac {
        num: Vec<MathNode>,
        den: Vec<MathNode>,
    },
    Binom {
        num: Vec<MathNode>,
        den: Vec<MathNode>,
    },
    Sqrt {
        deg: Option<Vec<MathNode>>,
        rad: Vec<MathNode>,
    },
    Accent {
        chr: String,
        base: Vec<MathNode>,
    },
    Bar {
        top: bool,
        base: Vec<MathNode>,
    },
    GroupChr {
        chr: String,
        pos_top: bool,
        base: Vec<MathNode>,
    },
    LimLow {
        base: Vec<MathNode>,
        lim: Vec<MathNode>,
    },
    LimUpp {
        base: Vec<MathNode>,
        lim: Vec<MathNode>,
    },
    Sub {
        base: Box<MathNode>,
        sub: Vec<MathNode>,
    },
    Sup {
        base: Box<MathNode>,
        sup: Vec<MathNode>,
    },
    SubSup {
        base: Box<MathNode>,
        sub: Vec<MathNode>,
        sup: Vec<MathNode>,
    },
    Nary {
        op: String,
        sub: Option<Vec<MathNode>>,
        sup: Option<Vec<MathNode>>,
        expr: Vec<MathNode>,
    },
    Delim {
        beg: String,
        end: String,
        content: Vec<MathNode>,
    },
    Matrix {
        beg: Option<String>,
        end: Option<String>,
        align: MatrixAlign,
        rows: Vec<Vec<Vec<MathNode>>>,
    },
}

const MAX_OMML_DEPTH: usize = 64;

/// Strict parser: returns `Err(OmmlError::UnsupportedMacro)` on unknown macros or environments.
pub fn parse(tokens: &[Token]) -> Result<Vec<MathNode>, OmmlError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        lenient: false,
    };
    parser.parse_sequence(None)
}

/// Lenient parser: gracefully degrades unknown macros/environments without discarding the
/// rest of the OMML expression, while still enforcing recursion depth limits.
pub fn parse_lenient(tokens: &[Token]) -> Result<Vec<MathNode>, OmmlError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        lenient: true,
    };
    parser.parse_sequence(None)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    lenient: bool,
}

fn classify_scoped_font(cmd: &str) -> Option<ScopedFont> {
    match cmd {
        "rm" | "rmfamily" | "upshape" | "tt" | "ttfamily" | "sf" | "sffamily" | "sc"
        | "scshape" | "normalfont" | "mdseries" | "oldstyle" => Some(ScopedFont::Plain),
        "bf" | "bfseries" => Some(ScopedFont::Bold),
        "it" | "itshape" | "sl" | "slshape" | "mit" => Some(ScopedFont::Italic),
        "cal" => Some(ScopedFont::Calligraphic),
        _ => None,
    }
}

impl<'a> Parser<'a> {
    fn skip_spaces(&mut self) {
        while matches!(self.tokens.get(self.pos), Some(Token::Space)) {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<&Token> {
        self.skip_spaces();
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        self.skip_spaces();
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn next_raw(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn enter_depth(&mut self) -> Result<(), OmmlError> {
        if self.depth >= MAX_OMML_DEPTH {
            return Err(OmmlError::SyntaxError(
                "expression nesting depth exceeded".to_string(),
            ));
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_sequence(&mut self, stop_on: Option<&str>) -> Result<Vec<MathNode>, OmmlError> {
        self.enter_depth()?;
        let mut nodes = Vec::new();
        let mut active_font: Option<ScopedFont> = None;

        while let Some(tok) = self.peek() {
            match tok {
                Token::RBrace => break,
                Token::Command(cmd) if stop_on == Some(cmd.as_str()) => break,
                Token::Command(cmd) if cmd == "end" => break,
                Token::Ampersand | Token::NewRow => break,
                // TeX 2.09 / Plain-TeX scoped font declarations: `{\rm eff}`, `{\bf M}`, `{\cal H}`
                Token::Command(cmd) if classify_scoped_font(cmd).is_some() => {
                    active_font = classify_scoped_font(cmd);
                    self.next();
                }
                // TeX infix fraction/binomial operators: `{a \over b}`, `{n \choose k}`, `{a \atop b}`
                Token::Command(cmd)
                    if matches!(cmd.as_str(), "over" | "atop" | "choose" | "brace" | "brack") =>
                {
                    let op = cmd.clone();
                    self.next();
                    let den = match self.parse_sequence(stop_on) {
                        Ok(d) => d,
                        Err(e) => {
                            self.depth -= 1;
                            return Err(e);
                        }
                    };
                    let num = std::mem::take(&mut nodes);
                    let combined = match op.as_str() {
                        "over" => MathNode::Frac { num, den },
                        "choose" => MathNode::Binom { num, den },
                        "brace" => MathNode::Delim {
                            beg: "{".to_string(),
                            end: "}".to_string(),
                            content: vec![MathNode::Matrix {
                                beg: None,
                                end: None,
                                align: MatrixAlign::Center,
                                rows: vec![vec![num], vec![den]],
                            }],
                        },
                        "brack" => MathNode::Delim {
                            beg: "[".to_string(),
                            end: "]".to_string(),
                            content: vec![MathNode::Matrix {
                                beg: None,
                                end: None,
                                align: MatrixAlign::Center,
                                rows: vec![vec![num], vec![den]],
                            }],
                        },
                        _ => MathNode::Matrix {
                            beg: None,
                            end: None,
                            align: MatrixAlign::Center,
                            rows: vec![vec![num], vec![den]],
                        },
                    };
                    nodes.push(combined);
                    break;
                }
                _ => {
                    let atom = match self.parse_atom() {
                        Ok(a) => a,
                        Err(e) => {
                            self.depth -= 1;
                            return Err(e);
                        }
                    };
                    let mut attached = match self.parse_scripts(atom) {
                        Ok(a) => a,
                        Err(e) => {
                            self.depth -= 1;
                            return Err(e);
                        }
                    };
                    // Absorb the summand/integrand into <m:nary><m:e> so Word never displays
                    // a dotted empty placeholder box next to ∑ / ∫ / ∏!
                    if let MathNode::Nary { ref mut expr, .. } = attached {
                        *expr = match self.parse_nary_operand(stop_on) {
                            Ok(v) => v,
                            Err(e) => {
                                self.depth -= 1;
                                return Err(e);
                            }
                        };
                    }
                    if let Some(font) = active_font {
                        attached = apply_scoped_font_node(attached, font);
                    }
                    nodes.push(attached);
                }
            }
        }
        self.depth -= 1;
        Ok(nodes)
    }

    /// Parses the multiplicative term immediately following an n-ary operator (`∑`, `∫`, `∏`),
    /// stopping cleanly before relational/additive separators (`=`, `+`, `-`, `<`, `>`, `,`, `;`).
    fn parse_nary_operand(&mut self, stop_on: Option<&str>) -> Result<Vec<MathNode>, OmmlError> {
        let mut expr = Vec::new();
        while let Some(tok) = self.peek() {
            match tok {
                Token::RBrace | Token::Ampersand | Token::NewRow => break,
                Token::Command(cmd)
                    if stop_on == Some(cmd.as_str())
                        || cmd == "end"
                        || matches!(
                            cmd.as_str(),
                            "over"
                                | "atop"
                                | "choose"
                                | "leq"
                                | "le"
                                | "leqslant"
                                | "geq"
                                | "ge"
                                | "geqslant"
                                | "neq"
                                | "ne"
                                | "approx"
                                | "equiv"
                                | "triangleq"
                                | "coloneqq"
                                | "implies"
                                | "iff"
                                | "rightarrow"
                                | "to"
                        ) =>
                {
                    break;
                }
                Token::Char('=' | '+' | '-' | '<' | '>' | ',' | ';') => break,
                _ => {
                    let atom = self.parse_atom()?;
                    let mut attached = self.parse_scripts(atom)?;
                    if let MathNode::Nary {
                        expr: ref mut inner_expr,
                        ..
                    } = attached
                    {
                        *inner_expr = self.parse_nary_operand(stop_on)?;
                    }
                    expr.push(attached);
                }
            }
        }
        Ok(expr)
    }

    fn parse_scripts(&mut self, mut base: MathNode) -> Result<MathNode, OmmlError> {
        let mut sub: Option<Vec<MathNode>> = None;
        let mut sup: Option<Vec<MathNode>> = None;

        while matches!(
            self.peek(),
            Some(Token::Command(c)) if c == "limits" || c == "nolimits"
        ) {
            self.next();
        }

        loop {
            match self.peek() {
                Some(Token::Underscore) => {
                    self.next();
                    sub = Some(self.parse_arg()?);
                }
                Some(Token::Caret) => {
                    self.next();
                    sup = Some(self.parse_arg()?);
                }
                _ => break,
            }
        }

        // Handle `\underbrace{...}_{label}` and `\overbrace{...}^{label}` cleanly
        if let MathNode::GroupChr { pos_top, .. } = &base {
            if !*pos_top {
                if let Some(s) = sub {
                    return Ok(MathNode::LimLow {
                        base: vec![base],
                        lim: s,
                    });
                }
            } else if let Some(p) = sup {
                return Ok(MathNode::LimUpp {
                    base: vec![base],
                    lim: p,
                });
            }
        }

        if let MathNode::Run { ref text, .. } = base {
            if matches!(
                text.as_str(),
                "∑" | "∫" | "∬" | "∭" | "∏" | "∮" | "∯" | "⋃" | "⋂" | "∐" | "⨁" | "⨂" | "⨆"
                    | "⋁" | "⋀"
            ) && (sub.is_some() || sup.is_some())
            {
                return Ok(MathNode::Nary {
                    op: text.clone(),
                    sub,
                    sup,
                    expr: Vec::new(),
                });
            }
            if matches!(
                text.as_str(),
                "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "arg max" | "arg min"
            ) {
                if let (Some(s), None) = (&sub, &sup) {
                    return Ok(MathNode::LimLow {
                        base: vec![base],
                        lim: s.clone(),
                    });
                }
            }
        }

        base = match (sub, sup) {
            (Some(s), Some(p)) => MathNode::SubSup {
                base: Box::new(base),
                sub: s,
                sup: p,
            },
            (Some(s), None) => MathNode::Sub {
                base: Box::new(base),
                sub: s,
            },
            (None, Some(p)) => MathNode::Sup {
                base: Box::new(base),
                sup: p,
            },
            (None, None) => base,
        };
        Ok(base)
    }

    fn parse_arg(&mut self) -> Result<Vec<MathNode>, OmmlError> {
        self.enter_depth()?;
        let res = match self.peek() {
            Some(Token::LBrace) => {
                self.next();
                let seq = self.parse_sequence(None);
                if seq.is_ok() && matches!(self.peek(), Some(Token::RBrace)) {
                    self.next();
                }
                seq
            }
            Some(_) => self.parse_atom().map(|a| vec![a]),
            None => Ok(Vec::new()),
        };
        self.depth -= 1;
        res
    }

    fn parse_bracket_arg(&mut self) -> Result<Option<Vec<MathNode>>, OmmlError> {
        if !matches!(self.peek(), Some(Token::LBracket)) {
            return Ok(None);
        }
        self.next();
        let mut nodes = Vec::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::RBracket) {
                self.next();
                break;
            }
            let atom = self.parse_atom()?;
            let attached = self.parse_scripts(atom)?;
            nodes.push(attached);
        }
        Ok(Some(nodes))
    }

    /// Reads raw text inside `{...}` while preserving spaces (crucial for `\text{hello world}` and `\text{有效 功率}`)
    /// and unwrapping nested text-formatting commands like `\text{\textbf{粗体}}`.
    fn parse_raw_group_text(&mut self) -> Result<String, OmmlError> {
        self.skip_spaces();
        if !matches!(self.tokens.get(self.pos), Some(Token::LBrace)) {
            if self.lenient {
                return Ok(match self.next_raw() {
                    Some(Token::Char(c)) => c.to_string(),
                    Some(Token::Command(c)) => map_symbol(&c).unwrap_or(&c).to_string(),
                    _ => String::new(),
                });
            }
            return Err(OmmlError::SyntaxError("expected '{'".to_string()));
        }
        self.next_raw();
        let mut out = String::new();
        let mut depth = 1usize;
        let mut unwrap_depths: Vec<usize> = Vec::new();
        while let Some(tok) = self.next_raw() {
            match tok {
                Token::LBrace => {
                    depth += 1;
                    out.push('{');
                }
                Token::RBrace => {
                    let cur = depth;
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    if unwrap_depths.last() == Some(&cur) {
                        unwrap_depths.pop();
                    } else {
                        out.push('}');
                    }
                }
                Token::Space => out.push(' '),
                Token::Char(c) => out.push(c),
                Token::Command(c) => {
                    if let Some(sym) = map_symbol(&c) {
                        out.push_str(sym);
                    } else if matches!(c.as_str(), "," | ";" | ":" | "quad" | "qquad" | " ") {
                        out.push(' ');
                    } else if matches!(
                        c.as_str(),
                        "textbf"
                            | "textit"
                            | "textrm"
                            | "textsf"
                            | "texttt"
                            | "textup"
                            | "textnormal"
                            | "emph"
                            | "underline"
                            | "rm"
                            | "bf"
                            | "it"
                            | "tt"
                            | "sf"
                            | "sc"
                            | "sl"
                            | "bfseries"
                            | "rmfamily"
                            | "itshape"
                            | "normalfont"
                    ) {
                        if matches!(self.tokens.get(self.pos), Some(Token::LBrace)) {
                            self.next_raw();
                            depth += 1;
                            unwrap_depths.push(depth);
                        }
                    } else {
                        out.push_str(&c);
                    }
                }
                Token::LBracket => out.push('['),
                Token::RBracket => out.push(']'),
                Token::Caret => out.push('^'),
                Token::Underscore => out.push('_'),
                Token::Ampersand => out.push('&'),
                Token::NewRow => out.push(' '),
            }
        }
        Ok(out)
    }

    /// Skips a TeX dimension argument such as `-3mu`, `1.5em`, `2pt` after `\mkern`/`\mskip`/`\kern`/`\hskip`/`\vskip`.
    fn skip_tex_dimension(&mut self) {
        self.skip_spaces();
        if matches!(self.tokens.get(self.pos), Some(Token::LBrace)) {
            let _ = self.parse_raw_group_text();
            return;
        }
        if matches!(self.tokens.get(self.pos), Some(Token::Char('+' | '-'))) {
            self.pos += 1;
        }
        let mut saw_num = false;
        while matches!(
            self.tokens.get(self.pos),
            Some(Token::Char(c)) if c.is_ascii_digit() || *c == '.'
        ) {
            saw_num = true;
            self.pos += 1;
        }
        if saw_num {
            self.skip_spaces();
            if let (Some(Token::Char(c1)), Some(Token::Char(c2))) =
                (self.tokens.get(self.pos), self.tokens.get(self.pos + 1))
            {
                let unit = [*c1, *c2];
                if matches!(
                    unit,
                    ['m', 'u']
                        | ['e', 'm']
                        | ['e', 'x']
                        | ['p', 't']
                        | ['p', 'c']
                        | ['i', 'n']
                        | ['c', 'm']
                        | ['m', 'm']
                        | ['p', 'x']
                        | ['s', 'p']
                        | ['b', 'p']
                ) {
                    self.pos += 2;
                }
            }
        }
    }

    fn parse_atom(&mut self) -> Result<MathNode, OmmlError> {
        let tok = self
            .next()
            .ok_or_else(|| OmmlError::SyntaxError("unexpected end of expression".to_string()))?;

        match tok {
            Token::LBrace => {
                let seq = self.parse_sequence(None)?;
                if matches!(self.peek(), Some(Token::RBrace)) {
                    self.next();
                }
                Ok(MathNode::Group(seq))
            }
            Token::Char('~') => Ok(MathNode::Run {
                text: "\u{00A0}".to_string(),
                style: RunStyle::Plain,
            }),
            Token::Char('\'') => Ok(MathNode::Run {
                text: "′".to_string(),
                style: RunStyle::Plain,
            }),
            Token::Char(c) => Ok(MathNode::Run {
                text: c.to_string(),
                style: if c.is_ascii_digit() || is_plain_math_char(c) {
                    RunStyle::Plain
                } else {
                    RunStyle::MathItalic
                },
            }),
            Token::LBracket => Ok(MathNode::Run {
                text: "[".to_string(),
                style: RunStyle::Plain,
            }),
            Token::RBracket => Ok(MathNode::Run {
                text: "]".to_string(),
                style: RunStyle::Plain,
            }),
            Token::Command(cmd) => self.parse_command(&cmd),
            other => {
                if self.lenient {
                    Ok(MathNode::Group(Vec::new()))
                } else {
                    Err(OmmlError::SyntaxError(format!("unexpected token: {other:?}")))
                }
            }
        }
    }

    fn parse_command(&mut self, cmd: &str) -> Result<MathNode, OmmlError> {
        // Standalone scoped font switch encountered outside `parse_sequence` (e.g., `x_\rm a`)
        if let Some(font) = classify_scoped_font(cmd) {
            return if self.peek().is_some()
                && !matches!(
                    self.peek(),
                    Some(Token::RBrace | Token::Ampersand | Token::NewRow)
                ) {
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(
                    inner
                        .into_iter()
                        .map(|n| apply_scoped_font_node(n, font))
                        .collect(),
                ))
            } else {
                Ok(MathNode::Group(Vec::new()))
            };
        }

        match cmd {
            "frac" | "dfrac" | "ddfrac" | "tfrac" | "cfrac" | "nicefrac" | "sfrac" => {
                let num = self.parse_arg()?;
                let den = self.parse_arg()?;
                Ok(MathNode::Frac { num, den })
            }
            "genfrac" => {
                let beg = self.parse_raw_group_text()?;
                let end = self.parse_raw_group_text()?;
                let thickness = self.parse_raw_group_text()?;
                let _style = self.parse_raw_group_text()?;
                let num = self.parse_arg()?;
                let den = self.parse_arg()?;
                let core = if thickness.trim() == "0pt" || thickness.trim() == "0" {
                    MathNode::Matrix {
                        beg: None,
                        end: None,
                        align: MatrixAlign::Center,
                        rows: vec![vec![num], vec![den]],
                    }
                } else {
                    MathNode::Frac { num, den }
                };
                if beg.is_empty() && end.is_empty() {
                    Ok(core)
                } else {
                    Ok(MathNode::Delim {
                        beg,
                        end,
                        content: vec![core],
                    })
                }
            }
            "binom" | "dbinom" | "tbinom" => {
                let num = self.parse_arg()?;
                let den = self.parse_arg()?;
                Ok(MathNode::Binom { num, den })
            }
            "sqrt" => {
                let deg = self.parse_bracket_arg()?;
                let rad = self.parse_arg()?;
                Ok(MathNode::Sqrt { deg, rad })
            }
            "boxed" | "fbox" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::BorderBox(inner))
            }
            "underbrace" => Ok(MathNode::GroupChr {
                chr: "⏟".to_string(),
                pos_top: false,
                base: self.parse_arg()?,
            }),
            "overbrace" => Ok(MathNode::GroupChr {
                chr: "⏞".to_string(),
                pos_top: true,
                base: self.parse_arg()?,
            }),
            "underbracket" => Ok(MathNode::GroupChr {
                chr: "⎵".to_string(),
                pos_top: false,
                base: self.parse_arg()?,
            }),
            "overbracket" => Ok(MathNode::GroupChr {
                chr: "⎴".to_string(),
                pos_top: true,
                base: self.parse_arg()?,
            }),
            "underrightarrow" => Ok(MathNode::GroupChr {
                chr: "→".to_string(),
                pos_top: false,
                base: self.parse_arg()?,
            }),
            "underleftarrow" => Ok(MathNode::GroupChr {
                chr: "←".to_string(),
                pos_top: false,
                base: self.parse_arg()?,
            }),
            "underleftrightarrow" => Ok(MathNode::GroupChr {
                chr: "↔".to_string(),
                pos_top: false,
                base: self.parse_arg()?,
            }),
            "hat" | "widehat" => Ok(MathNode::Accent {
                chr: "\u{0302}".to_string(),
                base: self.parse_arg()?,
            }),
            "tilde" | "widetilde" => Ok(MathNode::Accent {
                chr: "\u{0303}".to_string(),
                base: self.parse_arg()?,
            }),
            "vec" | "overrightarrow" => Ok(MathNode::Accent {
                chr: "\u{20D7}".to_string(),
                base: self.parse_arg()?,
            }),
            "overleftarrow" => Ok(MathNode::Accent {
                chr: "\u{20D6}".to_string(),
                base: self.parse_arg()?,
            }),
            "overleftrightarrow" => Ok(MathNode::Accent {
                chr: "\u{20E1}".to_string(),
                base: self.parse_arg()?,
            }),
            "check" | "widecheck" => Ok(MathNode::Accent {
                chr: "\u{030C}".to_string(),
                base: self.parse_arg()?,
            }),
            "breve" => Ok(MathNode::Accent {
                chr: "\u{0306}".to_string(),
                base: self.parse_arg()?,
            }),
            "acute" => Ok(MathNode::Accent {
                chr: "\u{0301}".to_string(),
                base: self.parse_arg()?,
            }),
            "grave" => Ok(MathNode::Accent {
                chr: "\u{0300}".to_string(),
                base: self.parse_arg()?,
            }),
            "mathring" => Ok(MathNode::Accent {
                chr: "\u{030A}".to_string(),
                base: self.parse_arg()?,
            }),
            "dot" => Ok(MathNode::Accent {
                chr: "\u{0307}".to_string(),
                base: self.parse_arg()?,
            }),
            "ddot" => Ok(MathNode::Accent {
                chr: "\u{0308}".to_string(),
                base: self.parse_arg()?,
            }),
            "dddot" => Ok(MathNode::Accent {
                chr: "\u{20DB}".to_string(),
                base: self.parse_arg()?,
            }),
            "ddddot" => Ok(MathNode::Accent {
                chr: "\u{20DC}".to_string(),
                base: self.parse_arg()?,
            }),
            "argmax" => Ok(MathNode::Run {
                text: "arg max".to_string(),
                style: RunStyle::Plain,
            }),
            "argmin" => Ok(MathNode::Run {
                text: "arg min".to_string(),
                style: RunStyle::Plain,
            }),
            "bar" | "overline" | "overbar" | "widebar" => Ok(MathNode::Bar {
                top: true,
                base: self.parse_arg()?,
            }),
            "underline" | "underbar" => Ok(MathNode::Bar {
                top: false,
                base: self.parse_arg()?,
            }),
            "overset" | "stackrel" => {
                let lim = self.parse_arg()?;
                let base = self.parse_arg()?;
                Ok(MathNode::LimUpp { base, lim })
            }
            "underset" => {
                let lim = self.parse_arg()?;
                let base = self.parse_arg()?;
                Ok(MathNode::LimLow { base, lim })
            }
            "xrightarrow" | "xleftarrow" | "xRightarrow" | "xLeftarrow" | "xleftrightarrow"
            | "xLeftrightarrow" | "xlongequal" | "xmapsto" | "xhookrightarrow"
            | "xhookleftarrow" | "xrightleftharpoons" => {
                let arrow = match cmd {
                    "xleftarrow" => "←",
                    "xRightarrow" => "⇒",
                    "xLeftarrow" => "⇐",
                    "xleftrightarrow" => "↔",
                    "xLeftrightarrow" => "⇔",
                    "xlongequal" => "=",
                    "xmapsto" => "↦",
                    "xhookrightarrow" => "↪",
                    "xhookleftarrow" => "↩",
                    "xrightleftharpoons" => "⇌",
                    _ => "→",
                };
                let below = self.parse_bracket_arg()?;
                let above = self.parse_arg()?;
                let mut node = MathNode::LimUpp {
                    base: vec![MathNode::Run {
                        text: arrow.to_string(),
                        style: RunStyle::Plain,
                    }],
                    lim: above,
                };
                if let Some(b) = below {
                    node = MathNode::LimLow {
                        base: vec![node],
                        lim: b,
                    };
                }
                Ok(node)
            }
            // Physics & quantum mechanics macros (common in DeepSeek/ChatGPT physics answers)
            "bra" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Delim {
                    beg: "⟨".to_string(),
                    end: "|".to_string(),
                    content: inner,
                })
            }
            "ket" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Delim {
                    beg: "|".to_string(),
                    end: "⟩".to_string(),
                    content: inner,
                })
            }
            "braket" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Delim {
                    beg: "⟨".to_string(),
                    end: "⟩".to_string(),
                    content: inner,
                })
            }
            "abs" => {
                if matches!(self.peek(), Some(Token::Char('*'))) {
                    self.next();
                }
                let inner = self.parse_arg()?;
                Ok(MathNode::Delim {
                    beg: "|".to_string(),
                    end: "|".to_string(),
                    content: inner,
                })
            }
            "norm" => {
                if matches!(self.peek(), Some(Token::Char('*'))) {
                    self.next();
                }
                let inner = self.parse_arg()?;
                Ok(MathNode::Delim {
                    beg: "‖".to_string(),
                    end: "‖".to_string(),
                    content: inner,
                })
            }
            "dd" => Ok(MathNode::Run {
                text: "d".to_string(),
                style: RunStyle::Plain,
            }),
            "dv" | "pdv" => {
                if matches!(self.peek(), Some(Token::Char('*'))) {
                    self.next();
                }
                let order = self.parse_bracket_arg()?;
                let d_sym = if cmd == "pdv" { "∂" } else { "d" };
                let d_node = MathNode::Run {
                    text: d_sym.to_string(),
                    style: RunStyle::Plain,
                };
                let first = self.parse_arg()?;
                let (num_body, den_var) = if matches!(self.peek(), Some(Token::LBrace)) {
                    (first, self.parse_arg()?)
                } else {
                    (Vec::new(), first)
                };
                let (num_d, den_d_var) = if let Some(ord) = order {
                    let top_d = MathNode::Sup {
                        base: Box::new(d_node.clone()),
                        sup: ord.clone(),
                    };
                    let bot_var = MathNode::Sup {
                        base: Box::new(MathNode::Group(den_var)),
                        sup: ord,
                    };
                    (top_d, vec![d_node, bot_var])
                } else {
                    let mut bot = vec![d_node.clone()];
                    bot.extend(den_var);
                    (d_node, bot)
                };
                let mut num = vec![num_d];
                num.extend(num_body);
                Ok(MathNode::Frac {
                    num,
                    den: den_d_var,
                })
            }
            "grad" => Ok(MathNode::Run {
                text: "∇".to_string(),
                style: RunStyle::Plain,
            }),
            "curl" => Ok(MathNode::Run {
                text: "∇×".to_string(),
                style: RunStyle::Plain,
            }),
            "laplacian" => Ok(MathNode::Sup {
                base: Box::new(MathNode::Run {
                    text: "∇".to_string(),
                    style: RunStyle::Plain,
                }),
                sup: vec![MathNode::Run {
                    text: "2".to_string(),
                    style: RunStyle::Plain,
                }],
            }),
            "order" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(vec![
                    MathNode::Run {
                        text: "𝒪".to_string(),
                        style: RunStyle::Plain,
                    },
                    MathNode::Delim {
                        beg: "(".to_string(),
                        end: ")".to_string(),
                        content: inner,
                    },
                ]))
            }
            // Chemistry (`mhchem`): `\ce{Nd2Fe14B}`, `\ce{H2O}`, `\pu{1.2e-3 J/m^2}`
            "ce" | "pu" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(apply_style(inner, RunStyle::Plain)))
            }
            // `siunitx`: `\SI{10}{\meter\per\second}`, `\si{...}`, `\unit{...}`, `\num{1.2e-3}`, `\ang{90}`
            "SI" => {
                let _opt = self.parse_bracket_arg()?;
                let val = self.parse_arg()?;
                let unit = self.parse_arg()?;
                let mut out = apply_style(val, RunStyle::Plain);
                out.push(MathNode::Run {
                    text: " ".to_string(),
                    style: RunStyle::Plain,
                });
                out.extend(apply_style(unit, RunStyle::Plain));
                Ok(MathNode::Group(out))
            }
            "si" | "unit" | "num" => {
                let _opt = self.parse_bracket_arg()?;
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(apply_style(inner, RunStyle::Plain)))
            }
            "ang" => {
                let _opt = self.parse_bracket_arg()?;
                let mut inner = apply_style(self.parse_arg()?, RunStyle::Plain);
                inner.push(MathNode::Run {
                    text: "°".to_string(),
                    style: RunStyle::Plain,
                });
                Ok(MathNode::Group(inner))
            }
            // `mathtools` / AMS: `\sideset{left}{right}\op`, `\prescript{sup}{sub}{base}`, `\cancelto{val}{expr}`
            "sideset" => {
                let left = self.parse_arg()?;
                let right = self.parse_arg()?;
                let op = self.parse_atom()?;
                let mut out = left;
                out.push(op);
                out.extend(right);
                Ok(MathNode::Group(out))
            }
            "prescript" => {
                let sup = self.parse_arg()?;
                let sub = self.parse_arg()?;
                let base = self.parse_arg()?;
                let pre = MathNode::SubSup {
                    base: Box::new(MathNode::Run {
                        text: String::new(),
                        style: RunStyle::Plain,
                    }),
                    sub,
                    sup,
                };
                let mut out = vec![pre];
                out.extend(base);
                Ok(MathNode::Group(out))
            }
            "cancelto" => {
                let _val = self.parse_arg()?;
                let expr = self.parse_arg()?;
                Ok(MathNode::Group(expr))
            }
            "textsuperscript" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Sup {
                    base: Box::new(MathNode::Run {
                        text: String::new(),
                        style: RunStyle::Plain,
                    }),
                    sup: vec![MathNode::Run {
                        text: txt,
                        style: RunStyle::Plain,
                    }],
                })
            }
            "textsubscript" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Sub {
                    base: Box::new(MathNode::Run {
                        text: String::new(),
                        style: RunStyle::Plain,
                    }),
                    sub: vec![MathNode::Run {
                        text: txt,
                        style: RunStyle::Plain,
                    }],
                })
            }
            "hdotsfor" => {
                let _opt = self.parse_bracket_arg()?;
                let _cols = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: "…".to_string(),
                    style: RunStyle::Plain,
                })
            }
            "text" | "textrm" | "mathrm" | "mbox" | "hbox" | "mathsf" | "texttt" | "mathtt"
            | "textnormal" | "textit" | "textsf" | "textup" | "textsc" | "textsl" | "textmd"
            | "symrm" | "intertext" | "shortintertext" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: txt,
                    style: RunStyle::Plain,
                })
            }
            "mathfrak" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: map_fraktur(&txt),
                    style: RunStyle::Plain,
                })
            }
            "eqref" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: format!("({txt})"),
                    style: RunStyle::Plain,
                })
            }
            "ref" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: txt,
                    style: RunStyle::Plain,
                })
            }
            "operatorname" | "operatornamewithlimits" => {
                // Support `\operatorname*{arg\,max}` and legacy `\operatornamewithlimits{...}`
                if matches!(self.peek(), Some(Token::Char('*'))) {
                    self.next();
                }
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: txt,
                    style: RunStyle::Plain,
                })
            }
            "mathbf" | "boldsymbol" | "bm" | "textbf" | "symbf" | "pmb" | "mathbfcal" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(apply_style(inner, RunStyle::Bold)))
            }
            "mathbb" | "mathbbm" | "symbb" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: map_blackboard_bold(&txt),
                    style: RunStyle::Plain,
                })
            }
            "mathcal" | "mathscr" | "symcal" => {
                let txt = self.parse_raw_group_text()?;
                Ok(MathNode::Run {
                    text: map_calligraphic(&txt),
                    style: RunStyle::Plain,
                })
            }
            "smash" => {
                let _ = self.parse_bracket_arg()?;
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(inner))
            }
            "substack" => {
                if !matches!(self.peek(), Some(Token::LBrace)) {
                    let inner = self.parse_arg()?;
                    return Ok(MathNode::Group(inner));
                }
                self.next();
                let mut rows: Vec<Vec<Vec<MathNode>>> = Vec::new();
                loop {
                    let line = self.parse_sequence(None)?;
                    rows.push(vec![line]);
                    match self.peek() {
                        Some(Token::NewRow) => {
                            self.next();
                        }
                        Some(Token::RBrace) => {
                            self.next();
                            break;
                        }
                        _ => break,
                    }
                }
                if rows.len() == 1 {
                    Ok(MathNode::Group(rows.into_iter().next().unwrap().into_iter().next().unwrap()))
                } else {
                    Ok(MathNode::Matrix {
                        beg: None,
                        end: None,
                        align: MatrixAlign::Center,
                        rows,
                    })
                }
            }
            "qty" => {
                let _opt = self.parse_bracket_arg()?;
                let first = self.parse_arg()?;
                if matches!(self.peek(), Some(Token::LBrace)) {
                    let unit = self.parse_arg()?;
                    let mut out = apply_style(first, RunStyle::Plain);
                    out.push(MathNode::Run {
                        text: " ".to_string(),
                        style: RunStyle::Plain,
                    });
                    out.extend(apply_style(unit, RunStyle::Plain));
                    Ok(MathNode::Group(out))
                } else {
                    Ok(MathNode::Group(first))
                }
            }
            "mathrel" | "mathbin" | "mathord" | "mathop" | "mathopen" | "mathclose"
            | "mathpunct" | "emph" | "mathclap" | "mathllap" | "mathrlap" | "clap" | "llap"
            | "rlap" | "eval" | "textcircled" | "ensuremath" | "shoveleft" | "shoveright"
            | "mathlarger" | "mathsmaller" => {
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(inner))
            }
            "mathit" | "mathnormal" | "symit" | "cancel" | "bcancel" | "xcancel" | "sout"
            | "color" | "textcolor" | "colorbox" | "mathcolor" => {
                if matches!(cmd, "color" | "textcolor" | "colorbox" | "mathcolor") {
                    let _ = self.parse_raw_group_text()?;
                    if cmd == "color" {
                        return Ok(MathNode::Group(Vec::new()));
                    }
                }
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(inner))
            }
            "not" => {
                let next_tok = self.next();
                let negated = match next_tok {
                    Some(Token::Char('=')) => "≠",
                    Some(Token::Char('<')) => "≮",
                    Some(Token::Char('>')) => "≯",
                    Some(Token::Command(c)) => match c.as_str() {
                        "in" => "∉",
                        "ni" => "∌",
                        "subset" => "⊄",
                        "subseteq" => "⊈",
                        "supset" => "⊅",
                        "supseteq" => "⊉",
                        "equiv" => "≢",
                        "sim" => "≁",
                        "approx" => "≉",
                        "cong" => "≇",
                        "parallel" => "∦",
                        "mid" => "∤",
                        _ => "≠",
                    },
                    _ => "≠",
                };
                Ok(MathNode::Run {
                    text: negated.to_string(),
                    style: RunStyle::Plain,
                })
            }
            "middle" => {
                let d = self.parse_delim_token();
                Ok(MathNode::Run {
                    text: d,
                    style: RunStyle::Plain,
                })
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits"
            | "nolimits" | "nonumber" | "notag" | "allowbreak" | "strut" | "mathstrut" | "big"
            | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr"
            | "Biggl" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" | "tiny" | "scriptsize"
            | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge"
            | "Huge" | "centering" | "noindent" | "protect" | "relax" | "hline" | "hdashline" => {
                Ok(MathNode::Group(Vec::new()))
            }
            "multicolumn" => {
                let _cols = self.parse_raw_group_text()?;
                let _align = self.parse_raw_group_text()?;
                let inner = self.parse_arg()?;
                Ok(MathNode::Group(inner))
            }
            "left" => {
                let beg = self.parse_delim_token();
                let content = self.parse_sequence(Some("right"))?;
                let end = if matches!(self.peek(), Some(Token::Command(c)) if c == "right") {
                    self.next();
                    self.parse_delim_token()
                } else {
                    String::new()
                };
                Ok(MathNode::Delim { beg, end, content })
            }
            "begin" => {
                let env = self.parse_raw_group_text()?;
                self.parse_environment(env.trim())
            }
            "tag" | "label" | "phantom" | "hphantom" | "vphantom" | "hspace" | "vspace"
            | "cline" | "eqno" | "leqno" => {
                if matches!(self.peek(), Some(Token::Char('*'))) {
                    self.next();
                }
                if matches!(self.peek(), Some(Token::LBrace)) {
                    let _ = self.parse_raw_group_text()?;
                }
                Ok(MathNode::Group(Vec::new()))
            }
            "mkern" | "mskip" | "kern" | "hskip" | "vskip" => {
                self.skip_tex_dimension();
                Ok(MathNode::Group(Vec::new()))
            }
            "," | ";" | ":" | "!" | "quad" | "qquad" | " " | "enspace" | "thinspace" | "medspace"
            | "thickspace" | "negthinspace" | "negmedspace" | "negthickspace" => {
                Ok(MathNode::Run {
                    text: " ".to_string(),
                    style: RunStyle::Plain,
                })
            }
            "|" => Ok(MathNode::Run {
                text: "‖".to_string(),
                style: RunStyle::Plain,
            }),
            "{" | "}" | "%" | "$" | "#" | "_" | "&" => Ok(MathNode::Run {
                text: cmd.to_string(),
                style: RunStyle::Plain,
            }),
            other => {
                if let Some(sym) = map_symbol(other) {
                    Ok(MathNode::Run {
                        text: sym.to_string(),
                        style: RunStyle::Plain,
                    })
                } else if is_standard_function(other) {
                    Ok(MathNode::Run {
                        text: other.to_string(),
                        style: RunStyle::Plain,
                    })
                } else if self.lenient {
                    // Graceful degradation: unwrap `{...}` argument of unknown wrapper macros,
                    // or emit the command name upright so the rest of the equation stays native OMML.
                    if matches!(self.peek(), Some(Token::LBrace)) {
                        let inner = self.parse_arg()?;
                        Ok(MathNode::Group(inner))
                    } else {
                        Ok(MathNode::Run {
                            text: other.to_string(),
                            style: RunStyle::Plain,
                        })
                    }
                } else {
                    Err(OmmlError::UnsupportedMacro(format!("\\{other}")))
                }
            }
        }
    }

    fn parse_delim_token(&mut self) -> String {
        match self.next() {
            Some(Token::Char('.')) => String::new(),
            Some(Token::Char(c)) => c.to_string(),
            Some(Token::LBracket) => "[".to_string(),
            Some(Token::RBracket) => "]".to_string(),
            Some(Token::Command(c)) => match c.as_str() {
                "{" | "lbrace" => "{".to_string(),
                "}" | "rbrace" => "}".to_string(),
                "langle" => "⟨".to_string(),
                "rangle" => "⟩".to_string(),
                "lfloor" => "⌊".to_string(),
                "rfloor" => "⌋".to_string(),
                "lceil" => "⌈".to_string(),
                "rceil" => "⌉".to_string(),
                "|" | "Vert" | "lVert" | "rVert" => "‖".to_string(),
                "vert" | "lvert" | "rvert" => "|".to_string(),
                "llbracket" => "⟦".to_string(),
                "rrbracket" => "⟧".to_string(),
                other => other.to_string(),
            },
            _ => String::new(),
        }
    }

    fn parse_environment(&mut self, env: &str) -> Result<MathNode, OmmlError> {
        if matches!(
            env,
            "equation" | "equation*" | "subequations" | "displaymath" | "math" | "dmath" | "dmath*"
        ) {
            let seq = self.parse_sequence(None)?;
            if matches!(self.peek(), Some(Token::Command(c)) if c == "end") {
                self.next();
                let _ = self.parse_raw_group_text()?;
            }
            return Ok(MathNode::Group(seq));
        }

        if matches!(
            env,
            "array" | "tabular" | "tabular*" | "alignat" | "alignat*" | "alignedat" | "alignedat*" | "numcases" | "subnumcases"
        ) && matches!(self.peek(), Some(Token::LBrace))
        {
            let _col_or_label = self.parse_raw_group_text()?;
        }
        if env == "empheq" {
            let _ = self.parse_bracket_arg()?;
            if matches!(self.peek(), Some(Token::LBrace)) {
                let _ = self.parse_raw_group_text()?;
            }
        }

        // Starred mathtools matrix environments accept an optional `[l]` / `[c]` / `[r]` alignment arg.
        let starred_align = if matches!(
            env,
            "pmatrix*" | "bmatrix*" | "Bmatrix*" | "vmatrix*" | "Vmatrix*" | "matrix*"
        ) {
            let opt = self.parse_bracket_arg()?;
            if let Some(nodes) = opt {
                if matches!(nodes.first(), Some(MathNode::Run { text, .. }) if text == "l") {
                    MatrixAlign::Left
                } else {
                    MatrixAlign::Center
                }
            } else {
                MatrixAlign::Center
            }
        } else {
            MatrixAlign::Center
        };

        let (beg, end, align) = match env {
            "pmatrix" => (Some("(".to_string()), Some(")".to_string()), MatrixAlign::Center),
            "pmatrix*" => (Some("(".to_string()), Some(")".to_string()), starred_align),
            "bmatrix" => (Some("[".to_string()), Some("]".to_string()), MatrixAlign::Center),
            "bmatrix*" => (Some("[".to_string()), Some("]".to_string()), starred_align),
            "Bmatrix" => (Some("{".to_string()), Some("}".to_string()), MatrixAlign::Center),
            "Bmatrix*" => (Some("{".to_string()), Some("}".to_string()), starred_align),
            "vmatrix" => (Some("|".to_string()), Some("|".to_string()), MatrixAlign::Center),
            "vmatrix*" => (Some("|".to_string()), Some("|".to_string()), starred_align),
            "Vmatrix" => (Some("‖".to_string()), Some("‖".to_string()), MatrixAlign::Center),
            "Vmatrix*" => (Some("‖".to_string()), Some("‖".to_string()), starred_align),
            "cases" | "dcases" | "cases*" | "dcases*" | "numcases" | "subnumcases" => {
                (Some("{".to_string()), Some(String::new()), MatrixAlign::Left)
            }
            "rcases" | "drcases" | "rcases*" | "drcases*" => {
                (Some(String::new()), Some("}".to_string()), MatrixAlign::Left)
            }
            "aligned" | "align" | "align*" | "flalign" | "flalign*" | "alignat" | "alignat*"
            | "alignedat" | "alignedat*" | "empheq" | "split" | "eqnarray" | "eqnarray*"
            | "multline" | "multline*" => (None, None, MatrixAlign::Left),
            "gather" | "gather*" | "gathered" => (None, None, MatrixAlign::Center),
            "matrix" | "smallmatrix" | "array" | "subarray" | "tabular" | "tabular*" => (None, None, MatrixAlign::Center),
            "matrix*" => (None, None, starred_align),
            other if self.lenient => {
                let _ = other;
                (None, None, MatrixAlign::Left)
            }
            other => return Err(OmmlError::UnsupportedMacro(format!("\\begin{{{other}}}"))),
        };

        let mut rows: Vec<Vec<Vec<MathNode>>> = Vec::new();
        let mut current_row: Vec<Vec<MathNode>> = Vec::new();

        loop {
            let cell = self.parse_sequence(None)?;
            current_row.push(cell);

            match self.peek() {
                Some(Token::Ampersand) => {
                    self.next();
                }
                Some(Token::NewRow) => {
                    self.next();
                    let _ = self.parse_bracket_arg()?;
                    rows.push(current_row);
                    current_row = Vec::new();
                }
                Some(Token::Command(c)) if c == "end" => {
                    self.next();
                    let _end_env = self.parse_raw_group_text()?;
                    if !current_row.is_empty() {
                        rows.push(current_row);
                    }
                    break;
                }
                None => {
                    if !current_row.is_empty() {
                        rows.push(current_row);
                    }
                    break;
                }
                _ => break,
            }
        }

        Ok(MathNode::Matrix {
            beg,
            end,
            align,
            rows,
        })
    }
}

fn apply_style(nodes: Vec<MathNode>, style: RunStyle) -> Vec<MathNode> {
    nodes
        .into_iter()
        .map(|n| apply_style_node(n, style))
        .collect()
}

fn apply_style_node(node: MathNode, style: RunStyle) -> MathNode {
    match node {
        MathNode::Run { text, .. } => MathNode::Run { text, style },
        MathNode::Group(ch) => MathNode::Group(apply_style(ch, style)),
        MathNode::Sub { base, sub } => MathNode::Sub {
            base: Box::new(apply_style_node(*base, style)),
            sub,
        },
        MathNode::Sup { base, sup } => MathNode::Sup {
            base: Box::new(apply_style_node(*base, style)),
            sup,
        },
        MathNode::SubSup { base, sub, sup } => MathNode::SubSup {
            base: Box::new(apply_style_node(*base, style)),
            sub,
            sup,
        },
        other => other,
    }
}

fn apply_scoped_font_node(node: MathNode, font: ScopedFont) -> MathNode {
    match font {
        ScopedFont::Plain => apply_style_node(node, RunStyle::Plain),
        ScopedFont::Bold => apply_style_node(node, RunStyle::Bold),
        ScopedFont::Italic => apply_style_node(node, RunStyle::MathItalic),
        ScopedFont::Calligraphic => apply_calligraphic_node(node),
    }
}

fn apply_calligraphic_node(node: MathNode) -> MathNode {
    match node {
        MathNode::Run { text, .. } => MathNode::Run {
            text: map_calligraphic(&text),
            style: RunStyle::Plain,
        },
        MathNode::Group(ch) => {
            MathNode::Group(ch.into_iter().map(apply_calligraphic_node).collect())
        }
        MathNode::Sub { base, sub } => MathNode::Sub {
            base: Box::new(apply_calligraphic_node(*base)),
            sub,
        },
        MathNode::Sup { base, sup } => MathNode::Sup {
            base: Box::new(apply_calligraphic_node(*base)),
            sup,
        },
        MathNode::SubSup { base, sub, sup } => MathNode::SubSup {
            base: Box::new(apply_calligraphic_node(*base)),
            sub,
            sup,
        },
        other => other,
    }
}

fn map_blackboard_bold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'A' => '𝔸',
            'B' => '𝔹',
            'C' => 'ℂ',
            'D' => '𝔻',
            'E' => '𝔼',
            'F' => '𝔽',
            'G' => '𝔾',
            'H' => 'ℍ',
            'I' => '𝕀',
            'J' => '𝕁',
            'K' => '𝕂',
            'L' => '𝕃',
            'M' => '𝕄',
            'N' => 'ℕ',
            'O' => '𝕆',
            'P' => 'ℙ',
            'Q' => 'ℚ',
            'R' => 'ℝ',
            'S' => '𝕊',
            'T' => '𝕋',
            'U' => '𝕌',
            'V' => '𝕍',
            'W' => '𝕎',
            'X' => '𝕏',
            'Y' => '𝕐',
            'Z' => 'ℤ',
            '0' => '𝟘',
            '1' => '𝟙',
            other => other,
        })
        .collect()
}

fn map_calligraphic(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'A' => '𝒜',
            'B' => 'ℬ',
            'C' => '𝒞',
            'D' => '𝒟',
            'E' => 'ℰ',
            'F' => 'ℱ',
            'G' => '𝒢',
            'H' => 'ℋ',
            'I' => 'ℐ',
            'J' => '𝒥',
            'K' => '𝒦',
            'L' => 'ℒ',
            'M' => 'ℳ',
            'N' => '𝒩',
            'O' => '𝒪',
            'P' => '𝒫',
            'Q' => '𝒬',
            'R' => 'ℛ',
            'S' => '𝒮',
            'T' => '𝒯',
            'U' => '𝒰',
            'V' => '𝒱',
            'W' => '𝒲',
            'X' => '𝒳',
            'Y' => '𝒴',
            'Z' => '𝒵',
            other => other,
        })
        .collect()
}

fn is_standard_function(cmd: &str) -> bool {
    matches!(
        cmd,
        "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan"
            | "arccot" | "arcsec" | "arccsc" | "sinh" | "cosh" | "tanh" | "coth" | "sech"
            | "csch" | "arsinh" | "arcosh" | "artanh" | "log" | "ln" | "lg" | "log2" | "log10"
            | "exp" | "lim" | "limsup" | "liminf" | "injlim" | "projlim" | "varliminf"
            | "varlimsup" | "varinjlim" | "varprojlim" | "max" | "min" | "sup" | "inf" | "arg"
            | "deg" | "det" | "dim" | "gcd" | "lcm" | "Pr" | "mod" | "bmod" | "pmod" | "tr"
            | "rank" | "ker" | "hom" | "img" | "span" | "supp" | "vol" | "diag" | "sgn" | "sign"
            | "var" | "cov" | "erf" | "erfc" | "atan2" | "rot" | "Res" | "Ord" | "softmax"
            | "sigmoid" | "ReLU" | "GELU" | "SiLU" | "LayerNorm" | "MSE" | "MAE" | "RMSE"
            | "KL" | "ELBO" | "Attn" | "Attention" | "FFN" | "MLP" | "Softmax" | "Sigmoid"
            | "Tanh" | "Exp"
    )
}

fn map_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" | "varkappa" => "κ",
        "lambda" => "λ",
        "mu" | "micro" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "varpi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" | "varsigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" | "ohm" => "Ω",
        "digamma" => "ϝ",
        "imath" => "ı",
        "jmath" => "ȷ",
        "times" => "×",
        "cdot" | "cdotp" | "ldotp" => "·",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "lt" => "<",
        "gt" => ">",
        "leq" | "le" | "leqslant" => "≤",
        "geq" | "ge" | "geqslant" => "≥",
        "neq" | "ne" => "≠",
        "nless" => "≮",
        "ngtr" => "≯",
        "nleq" | "nleqslant" => "≰",
        "ngeq" | "ngeqslant" => "≱",
        "approx" | "thickapprox" => "≈",
        "approxeq" => "≊",
        "equiv" => "≡",
        "triangleq" => "≜",
        "coloneqq" | "coloneq" => "≔",
        "eqqcolon" | "eqcolon" => "≕",
        "propto" | "varpropto" => "∝",
        "ll" => "≪",
        "gg" => "≫",
        "lll" => "⋘",
        "ggg" => "⋙",
        "lesssim" => "≲",
        "gtrsim" => "≳",
        "lessapprox" => "⪅",
        "gtrapprox" => "⪆",
        "prec" => "≺",
        "succ" => "≻",
        "preceq" => "≼",
        "succeq" => "≽",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "oiint" => "∯",
        "bigcup" => "⋃",
        "bigcap" => "⋂",
        "bigsqcup" => "⨆",
        "bigoplus" => "⨁",
        "bigotimes" => "⨂",
        "bigvee" => "⋁",
        "bigwedge" => "⋀",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "backepsilon" => "϶",
        "subset" => "⊂",
        "supset" => "⊃",
        "subseteq" => "⊆",
        "supseteq" => "⊇",
        "nsubseteq" => "⊈",
        "nsupseteq" => "⊉",
        "subsetneq" => "⊊",
        "supsetneq" => "⊋",
        "cup" => "∪",
        "cap" => "∩",
        "uplus" => "⊎",
        "sqcap" => "⊓",
        "sqcup" => "⊔",
        "setminus" | "smallsetminus" => "∖",
        "emptyset" | "varnothing" => "∅",
        "complement" => "∁",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "barwedge" => "⊼",
        "veebar" => "⊻",
        "oplus" => "⊕",
        "ominus" => "⊖",
        "otimes" => "⊗",
        "oslash" => "⊘",
        "odot" => "⊙",
        "dotplus" => "∔",
        "divideontimes" => "⋇",
        "amalg" => "⨿",
        "wr" => "≀",
        "ltimes" => "⋉",
        "rtimes" => "⋊",
        "dagger" | "dag" => "†",
        "ddagger" | "ddag" => "‡",
        "star" => "⋆",
        "ast" => "∗",
        "circ" => "∘",
        "bigcirc" => "◯",
        "bullet" => "•",
        "mid" | "vert" | "lvert" | "rvert" | "textbar" => "|",
        "nmid" => "∤",
        "Vert" | "lVert" | "rVert" => "‖",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "llbracket" => "⟦",
        "rrbracket" => "⟧",
        "rightarrow" | "to" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "longrightarrow" => "⟶",
        "longleftarrow" => "⟵",
        "longleftrightarrow" => "⟷",
        "Longleftrightarrow" => "⟺",
        "Longrightarrow" => "⟹",
        "Longleftarrow" | "impliedby" => "⟸",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "nleftarrow" => "↚",
        "nrightarrow" => "↛",
        "nleftrightarrow" => "↮",
        "nLeftarrow" => "⇍",
        "nRightarrow" => "⇏",
        "nLeftrightarrow" => "⇎",
        "mapsto" => "↦",
        "longmapsto" => "⟼",
        "hookrightarrow" => "↪",
        "hookleftarrow" => "↩",
        "rightharpoonup" => "⇀",
        "rightharpoondown" => "⇁",
        "leftharpoonup" => "↼",
        "leftharpoondown" => "↽",
        "rightleftharpoons" => "⇌",
        "leftrightharpoons" => "⇋",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "therefore" => "∴",
        "because" => "∵",
        "dots" | "ldots" | "hdots" | "dotsc" | "dotso" => "…",
        "cdots" | "dotsb" | "dotsi" | "dotsm" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "iddots" => "⋰",
        "degree" | "textdegree" => "°",
        "celsius" => "℃",
        "AA" | "angstrom" => "Å",
        "perp" => "⊥",
        "parallel" => "∥",
        "nparallel" => "∦",
        "angle" => "∠",
        "measuredangle" => "∡",
        "sphericalangle" => "∢",
        "triangle" | "bigtriangleup" => "△",
        "triangledown" | "bigtriangledown" => "▽",
        "triangleleft" => "◁",
        "triangleright" => "▷",
        "blacktriangle" => "▲",
        "blacktriangledown" => "▼",
        "Box" | "square" => "□",
        "blacksquare" => "■",
        "diamond" | "lozenge" => "◇",
        "blacklozenge" => "⧫",
        "sim" | "thicksim" => "∼",
        "nsim" => "≁",
        "backsim" => "∽",
        "backsimeq" => "⋍",
        "simeq" => "≃",
        "cong" => "≅",
        "ncong" => "≇",
        "asymp" => "≍",
        "doteq" => "≐",
        "circeq" => "≗",
        "fallingdotseq" => "≒",
        "risingdotseq" => "≓",
        "models" | "vDash" => "⊨",
        "nvDash" => "⊭",
        "vdash" => "⊢",
        "nvdash" => "⊬",
        "Vdash" => "⊩",
        "dashv" => "⊣",
        "bowtie" | "Join" => "⋈",
        "sqsubset" => "⊏",
        "sqsubseteq" => "⊑",
        "sqsupset" => "⊐",
        "sqsupseteq" => "⊒",
        "top" => "⊤",
        "bot" => "⊥",
        "Uparrow" => "⇑",
        "Downarrow" => "⇓",
        "Updownarrow" => "⇕",
        "updownarrow" => "↕",
        "nearrow" => "↗",
        "searrow" => "↘",
        "swarrow" => "↙",
        "nwarrow" => "↖",
        "leadsto" | "rightsquigarrow" => "⇝",
        "twoheadrightarrow" => "↠",
        "twoheadleftarrow" => "↞",
        "curvearrowleft" => "↶",
        "curvearrowright" => "↷",
        "circlearrowleft" => "↺",
        "circlearrowright" => "↻",
        "rightrightarrows" => "⇉",
        "leftleftarrows" => "⇇",
        "leftrightarrows" => "⇆",
        "rightleftarrows" => "⇄",
        "hbar" | "hslash" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "aleph" => "ℵ",
        "beth" => "ℶ",
        "gimel" => "ℷ",
        "daleth" => "ℸ",
        "mho" => "℧",
        "wp" => "℘",
        "surd" => "√",
        "checkmark" => "✓",
        "prime" => "′",
        "colon" => ":",
        "backslash" | "textbackslash" => "\\",
        "slash" => "/",
        "textunderscore" => "_",
        "textasciitilde" => "~",
        "textasciicircum" => "^",
        "S" => "§",
        "P" => "¶",
        "arg" => "arg",
        // siunitx unit macros
        "meter" | "metre" => "m",
        "second" => "s",
        "kelvin" => "K",
        "tesla" => "T",
        "ampere" => "A",
        "volt" => "V",
        "watt" => "W",
        "joule" => "J",
        "newton" => "N",
        "pascal" => "Pa",
        "hertz" => "Hz",
        "gram" => "g",
        "kilogram" => "kg",
        "milli" => "m",
        "nano" => "n",
        "pico" => "p",
        "kilo" => "k",
        "mega" => "M",
        "giga" => "G",
        "centi" => "c",
        "per" => "/",
        "squared" => "²",
        "cubed" => "³",
        _ => return None,
    })
}

fn is_plain_math_char(c: char) -> bool {
    matches!(
        c,
        '+' | '-' | '=' | '<' | '>' | ',' | ';' | ':' | '.' | '!' | '?' | '(' | ')' | '/' | '*'
            | '|' | '×' | '÷' | '±' | '∓' | '≤' | '≥' | '≠' | '≈' | '≡' | '∞' | '∂' | '∇' | '→'
            | '←' | '↔' | '⇒' | '⇔' | '·' | '°' | '℃' | 'Å' | '′' | '″' | '∑' | '∫' | '∏' | 'Γ'
            | 'Δ' | 'Θ' | 'Λ' | 'Ξ' | 'Π' | 'Σ' | 'Φ' | 'Ψ' | 'Ω'
    )
}

fn map_fraktur(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'A' => '𝔄',
            'B' => '𝔅',
            'C' => 'ℭ',
            'D' => '𝔇',
            'E' => '𝔈',
            'F' => '𝔉',
            'G' => '𝔊',
            'H' => 'ℌ',
            'I' => 'ℑ',
            'J' => '𝔍',
            'K' => '𝔎',
            'L' => '𝔏',
            'M' => '𝔐',
            'N' => '𝔑',
            'O' => '𝔒',
            'P' => '𝔓',
            'Q' => '𝔔',
            'R' => 'ℜ',
            'S' => '𝔖',
            'T' => '𝔗',
            'U' => '𝔘',
            'V' => '𝔙',
            'W' => '𝔚',
            'X' => '𝔛',
            'Y' => '𝔜',
            'Z' => 'ℨ',
            'a' => '𝔞',
            'b' => '𝔟',
            'c' => '𝔠',
            'd' => '𝔡',
            'e' => '𝔢',
            'f' => '𝔣',
            'g' => '𝔤',
            'h' => '𝔥',
            'i' => '𝔦',
            'j' => '𝔧',
            'k' => '𝔨',
            'l' => '𝔩',
            'm' => '𝔪',
            'n' => '𝔫',
            'o' => '𝔬',
            'p' => '𝔭',
            'q' => '𝔮',
            'r' => '𝔯',
            's' => '𝔰',
            't' => '𝔱',
            'u' => '𝔲',
            'v' => '𝔳',
            'w' => '𝔴',
            'x' => '𝔵',
            'y' => '𝔶',
            'z' => '𝔷',
            other => other,
        })
        .collect()
}

pub(crate) fn is_known_latex_command(cmd: &str) -> bool {
    if map_symbol(cmd).is_some()
        || is_standard_function(cmd)
        || classify_scoped_font(cmd).is_some()
    {
        return true;
    }
    matches!(
        cmd,
        "frac" | "dfrac" | "ddfrac" | "tfrac" | "cfrac" | "nicefrac" | "sfrac" | "genfrac"
            | "binom" | "dbinom" | "tbinom" | "sqrt" | "boxed" | "fbox" | "underbrace"
            | "overbrace" | "underbracket" | "overbracket" | "underrightarrow"
            | "underleftarrow" | "underleftrightarrow" | "hat" | "widehat" | "tilde" | "widetilde"
            | "vec" | "overrightarrow" | "overleftarrow" | "overleftrightarrow" | "check"
            | "widecheck" | "breve" | "acute" | "grave" | "mathring" | "dot" | "ddot" | "dddot"
            | "ddddot" | "argmax" | "argmin" | "bar" | "overline" | "overbar" | "widebar"
            | "underline" | "underbar" | "overset" | "stackrel" | "underset" | "xrightarrow"
            | "xleftarrow" | "xRightarrow" | "xLeftarrow" | "xleftrightarrow" | "xLeftrightarrow"
            | "xlongequal" | "xmapsto" | "xhookrightarrow" | "xhookleftarrow"
            | "xrightleftharpoons" | "bra" | "ket" | "braket" | "abs" | "norm" | "dd" | "dv"
            | "pdv" | "grad" | "curl" | "laplacian" | "order" | "ce" | "pu" | "SI" | "si"
            | "unit" | "num" | "ang" | "sideset" | "prescript" | "cancelto" | "textsuperscript"
            | "textsubscript" | "hdotsfor" | "ensuremath" | "shoveleft" | "shoveright"
            | "mathlarger" | "mathsmaller" | "text" | "textrm"
            | "mathrm" | "mbox" | "hbox" | "mathsf" | "texttt" | "mathtt" | "mathfrak"
            | "textnormal" | "textit" | "textsf" | "textup" | "textsc" | "textsl" | "textmd"
            | "symrm" | "intertext" | "shortintertext" | "eqref" | "ref" | "operatorname"
            | "operatornamewithlimits" | "mathbf" | "boldsymbol" | "bm" | "textbf" | "symbf"
            | "pmb" | "mathbfcal" | "mathbb" | "mathbbm" | "symbb" | "mathcal" | "mathscr"
            | "symcal" | "smash" | "substack" | "mathrel" | "mathbin" | "mathord" | "mathop"
            | "mathopen" | "mathclose" | "mathpunct" | "emph" | "mathclap" | "mathllap"
            | "mathrlap" | "clap" | "llap" | "rlap" | "qty" | "eval" | "textcircled" | "mathit"
            | "mathnormal" | "symit" | "cancel" | "bcancel" | "xcancel" | "sout" | "color"
            | "textcolor" | "colorbox" | "mathcolor" | "not" | "middle" | "displaystyle"
            | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits" | "nolimits"
            | "nonumber" | "notag" | "allowbreak" | "strut" | "mathstrut" | "big" | "Big"
            | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr" | "Biggl"
            | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" | "tiny" | "scriptsize"
            | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge"
            | "Huge" | "centering" | "noindent" | "protect" | "relax" | "left" | "right"
            | "begin" | "end" | "tag" | "label" | "phantom" | "hphantom" | "vphantom" | "hspace"
            | "vspace" | "mkern" | "mskip" | "kern" | "hskip" | "vskip" | "quad" | "qquad"
            | "enspace" | "thinspace" | "medspace" | "thickspace" | "negthinspace"
            | "negmedspace" | "negthickspace" | "over" | "atop" | "choose" | "brace" | "brack"
            | "lbrace" | "rbrace" | "newline" | "hline" | "hdashline" | "cline" | "eqno"
            | "leqno" | "multicolumn" | "multirow" | "cr" | "sb" | "sp"
    )
}
