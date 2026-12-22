use crate::design::Palette;
use rune::{Color, Span};

const MAX_SPANS: usize = 16_384;

fn push(out: &mut Vec<Span>, start: usize, end: usize, color: Color) {
    if start < end && end <= u32::MAX as usize && out.len() < MAX_SPANS {
        out.push(Span::new(start, end).color(color));
    }
}

pub(super) fn spans(input: &str, p: Palette) -> Vec<Span> {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_SPANS {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        if i == bytes.len() {
            break;
        }
        if bytes[i] == b'#' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            push(&mut out, start, i, p.muted);
            continue;
        }
        if bytes[i..].starts_with(b"export")
            && bytes.get(i + 6).is_some_and(|b| matches!(b, b' ' | b'\t'))
        {
            push(&mut out, i, i + 6, p.orange);
            i += 6;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
        }
        let key = i;
        while i < bytes.len() && !matches!(bytes[i], b'=' | b'\n' | b'\r' | b' ' | b'\t') {
            i += 1;
        }
        push(&mut out, key, i, p.accent);
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        i += 1;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        let start = i;
        if i < bytes.len() && matches!(bytes[i], b'\'' | b'"') {
            let quote = bytes[i];
            i += 1;
            let mut segment = start;
            while i < bytes.len() {
                if bytes[i] == b'\\' && quote == b'"' && i + 1 < bytes.len() {
                    push(&mut out, segment, i, p.green);
                    let escape = i;
                    i += 1;
                    i += input[i..].chars().next().unwrap().len_utf8();
                    push(&mut out, escape, i, p.orange);
                    segment = i;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            push(&mut out, segment, i, p.green);
            while i < bytes.len() && bytes[i] != b'\n' {
                if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
                    let comment = i;
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    push(&mut out, comment, i, p.muted);
                    break;
                }
                i += 1;
            }
        } else {
            while i < bytes.len() && bytes[i] != b'\n' {
                if bytes[i] == b'#' && (i == start || bytes[i - 1].is_ascii_whitespace()) {
                    break;
                }
                i += 1;
            }
            let value = input[start..i].trim_end();
            let color = if matches!(value, "true" | "false")
                || (!value.is_empty() && value.parse::<f64>().is_ok())
            {
                p.orange
            } else {
                p.green
            };
            push(&mut out, start, start + value.len(), color);
            if i < bytes.len() && bytes[i] == b'#' {
                let comment = i;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                push(&mut out, comment, i, p.muted);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_dotenv_tokens_and_utf8_without_overlap() {
        let p = Palette::new(false);
        let input = "export NAME=\"한글\\n값 # 안녕\" # comment\nURL=https://example.test/#fragment\nENABLED=true\nPORT=42\n";
        let spans = spans(input, p);
        let tokens: Vec<_> = spans
            .iter()
            .map(|s| (&input[s.start as usize..s.end as usize], s.color.unwrap()))
            .collect();
        assert!(tokens.contains(&("export", p.orange)));
        assert!(tokens.contains(&("NAME", p.accent)));
        assert!(tokens.contains(&("\\n", p.orange)));
        assert!(tokens.contains(&("# comment", p.muted)));
        assert!(tokens.contains(&("https://example.test/#fragment", p.green)));
        assert!(tokens.contains(&("true", p.orange)));
        assert!(tokens.contains(&("42", p.orange)));
        assert!(spans.windows(2).all(|pair| pair[0].end <= pair[1].start));
        assert!(spans.iter().all(|s| !s.affects_layout()));
    }

    #[test]
    fn limits_spans_for_large_inputs() {
        let input = "A=1\n".repeat(262_144);
        assert!(spans(&input, Palette::new(false)).len() <= MAX_SPANS);
    }
}
