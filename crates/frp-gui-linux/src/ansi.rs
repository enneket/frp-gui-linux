//! 把子进程输出里的 ANSI SGR 颜色序列解析成「纯文本 + 样式段」。

/// ANSI 16 色前景色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnsiColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
}

/// 一段连续同一样式的文本；`start`/`end` 为纯文本中的字节偏移。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyledSpan {
    pub start: usize,
    pub end: usize,
    pub color: Option<AnsiColor>,
    pub bold: bool,
}

/// 解析结果：去掉转义序列后的文本 + 样式段。
#[derive(Debug, Default)]
pub struct ParsedLine {
    pub text: String,
    pub spans: Vec<StyledSpan>,
}

/// 解析一行文本，剥掉 SGR 转义序列并记录各段样式。
///
/// 不认识的转义序列按普通字符保留；超出 16 色的扩展色（`38;5;n` / `38;2;r;g;b`）
/// 只跳过参数，不改变颜色。
pub fn parse(line: &str) -> ParsedLine {
    let bytes = line.as_bytes();
    let mut out = ParsedLine::default();
    let mut style = Style::default();
    let mut seg_start: Option<usize> = None;
    let mut pos = 0usize;

    while pos < bytes.len() {
        let Some(rel) = line[pos..].find('\x1b') else {
            push_text(&mut out, &line[pos..], style, &mut seg_start);
            break;
        };
        let esc = pos + rel;
        push_text(&mut out, &line[pos..esc], style, &mut seg_start);
        if let Some((params, consumed)) = parse_sgr(&bytes[esc..]) {
            close_span(&mut out, &mut seg_start, style);
            apply_sgr(&params, &mut style);
            if style != Style::default() {
                seg_start = Some(out.text.len());
            }
            pos = esc + consumed;
        } else {
            // 不是合法 SGR：把 ESC 当普通字符保留。
            push_text(&mut out, "\x1b", style, &mut seg_start);
            pos = esc + 1;
        }
    }
    close_span(&mut out, &mut seg_start, style);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    color: Option<AnsiColor>,
    bold: bool,
}

fn push_text(out: &mut ParsedLine, text: &str, style: Style, seg_start: &mut Option<usize>) {
    if text.is_empty() {
        return;
    }
    if style == Style::default() {
        close_span(out, seg_start, style);
        out.text.push_str(text);
    } else {
        if seg_start.is_none() {
            *seg_start = Some(out.text.len());
        }
        out.text.push_str(text);
    }
}

fn close_span(out: &mut ParsedLine, seg_start: &mut Option<usize>, style: Style) {
    if let Some(start) = seg_start.take() {
        let end = out.text.len();
        if end > start {
            out.spans.push(StyledSpan {
                start,
                end,
                color: style.color,
                bold: style.bold,
            });
        }
    }
}

/// 从以 ESC 开头的字节串里解析 `ESC [ ... m`，返回 (参数列表, 消耗字节数)。
fn parse_sgr(bytes: &[u8]) -> Option<(Vec<u16>, usize)> {
    if bytes.get(1) != Some(&b'[') {
        return None;
    }
    let mut params = Vec::new();
    let mut cur: Option<u16> = None;
    let mut i = 2usize;
    // 参数串不该太长；异常输入直接当普通字符。
    let limit = 32usize.min(bytes.len());
    while i < limit {
        match bytes[i] {
            b'0'..=b'9' => {
                let digit = u16::from(bytes[i] - b'0');
                cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(digit));
            }
            b';' => {
                params.push(cur.take().unwrap_or(0));
            }
            b'm' => {
                params.push(cur.take().unwrap_or(0));
                return Some((params, i + 1));
            }
            _ => return None,
        }
        i += 1;
    }
    None
}

fn apply_sgr(params: &[u16], style: &mut Style) {
    let mut idx = 0usize;
    while idx < params.len() {
        match params[idx] {
            0 => *style = Style::default(),
            1 => style.bold = true,
            22 => style.bold = false,
            30..=37 => style.color = Some(palette(params[idx] - 30)),
            39 => style.color = None,
            90..=97 => style.color = Some(palette(params[idx] - 90)),
            38 | 48 | 58 => {
                // 扩展色：跳过后续参数，避免把颜色分量误当 SGR 码。
                match params.get(idx + 1) {
                    Some(5) => idx += 2,
                    Some(2) => idx += 4,
                    _ => {}
                }
            }
            _ => {}
        }
        idx += 1;
    }
}

fn palette(idx: u16) -> AnsiColor {
    match idx {
        0 => AnsiColor::Black,
        1 => AnsiColor::Red,
        2 => AnsiColor::Green,
        3 => AnsiColor::Yellow,
        4 => AnsiColor::Blue,
        5 => AnsiColor::Magenta,
        6 => AnsiColor::Cyan,
        _ => AnsiColor::White,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_line_has_no_spans() {
        let parsed = parse("[out] hello world");
        assert_eq!(parsed.text, "[out] hello world");
        assert!(parsed.spans.is_empty());
    }

    #[test]
    fn frpc_line_is_stripped_and_styled() {
        let parsed = parse(
            "\x1b[0m\x1b[1;34m2026-12-19 15:19:55.951 [I] [client/service.go:292] admin server listen\x1b[0m",
        );
        assert_eq!(
            parsed.text,
            "2026-12-19 15:19:55.951 [I] [client/service.go:292] admin server listen"
        );
        assert_eq!(
            parsed.spans,
            vec![StyledSpan {
                start: 0,
                end: parsed.text.len(),
                color: Some(AnsiColor::Blue),
                bold: true,
            }]
        );
    }

    #[test]
    fn reset_and_color_switch_mid_line() {
        let parsed = parse("a\x1b[31mb\x1b[0mc");
        assert_eq!(parsed.text, "abc");
        assert_eq!(
            parsed.spans,
            vec![StyledSpan {
                start: 1,
                end: 2,
                color: Some(AnsiColor::Red),
                bold: false,
            }]
        );
    }

    #[test]
    fn utf8_byte_offsets_are_correct() {
        let parsed = parse("开始\x1b[32m成功\x1b[0m结束");
        assert_eq!(parsed.text, "开始成功结束");
        assert_eq!(
            parsed.spans,
            vec![StyledSpan {
                start: 6,
                end: 12,
                color: Some(AnsiColor::Green),
                bold: false,
            }]
        );
        assert_eq!(parsed.text.get(6..12), Some("成功"));
    }

    #[test]
    fn extended_color_params_are_skipped() {
        let parsed = parse("\x1b[38;5;34mx\x1b[38;2;255;0;0my");
        assert_eq!(parsed.text, "xy");
        assert!(parsed.spans.is_empty());
    }

    #[test]
    fn non_sgr_escape_is_kept_literally() {
        let parsed = parse("a\x1bb");
        assert_eq!(parsed.text, "a\x1bb");
        assert!(parsed.spans.is_empty());
    }

    #[test]
    fn bold_off_keeps_color() {
        let parsed = parse("\x1b[1;33mw\x1b[22ma");
        assert_eq!(parsed.text, "wa");
        assert_eq!(parsed.spans.len(), 2);
        assert_eq!(parsed.spans[0].start..parsed.spans[0].end, 0..1);
        assert!(parsed.spans[0].bold);
        assert_eq!(parsed.spans[1].start..parsed.spans[1].end, 1..2);
        assert!(!parsed.spans[1].bold);
        assert_eq!(parsed.spans[1].color, Some(AnsiColor::Yellow));
    }
}
