//! 终端排版：按显示宽度对齐（中文占两格）、自动折行、两栏并排、进度条和迷你曲线。

/// 单屏的宽度（显示格）。两屏并排再加中缝，一行 149 格。
pub const PANEL_WIDTH: usize = 73;
/// 中缝（3 格）。
const GUTTER: &str = " │ ";

/// 文本的显示宽度：中日韩字符和全角标点占两格，ANSI 颜色码不占位。
///
/// 弯引号、破折号、省略号、间隔号、方块和箭头这些“东亚宽度不明确”的字符按一格算：
/// 终端默认就是这么画的。
pub fn shown_width(text: &str) -> usize {
    let mut width = 0;
    let mut in_escape = false;
    for c in text.chars() {
        if in_escape {
            in_escape = c != 'm';
        } else if c == '\u{1b}' {
            in_escape = true;
        } else {
            width += char_width(c);
        }
    }
    width
}

fn char_width(c: char) -> usize {
    if is_wide(c) { 2 } else { 1 }
}

fn is_wide(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{115f}'
        | '\u{2e80}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ff60}'
        | '\u{ffe0}'..='\u{ffe6}'
    )
}

/// 右侧补空格到指定显示宽度。
pub fn pad_right(text: &str, width: usize) -> String {
    let padding = width.saturating_sub(shown_width(text));
    format!("{text}{}", " ".repeat(padding))
}

/// 左侧补空格到指定显示宽度。
pub fn pad_left(text: &str, width: usize) -> String {
    let padding = width.saturating_sub(shown_width(text));
    format!("{}{text}", " ".repeat(padding))
}

/// 把一段文本折成不超过 `width` 格的若干行。第一行前面加 `first`，后续各行加 `rest`
/// （两者都计入宽度）。
///
/// 断行只落在“原子”之间：一个汉字、一段连着的西文（数字、单位、编号不会被拆成两行）、
/// 一个空格。收尾的标点不顶行首，开头的括号、引号不留行尾，行首行尾的空格丢掉。
pub fn wrap(first: &str, rest: &str, text: &str, width: usize) -> Vec<String> {
    let rest_width = shown_width(rest);
    // 一行里正文最少也要放得下一个原子。
    let room = width.saturating_sub(rest_width).max(2);
    let mut lines = Vec::new();
    for (index, paragraph) in text.lines().enumerate() {
        let mut lead = if index == 0 { first } else { rest };
        let mut used = shown_width(lead);
        let mut current: Vec<&str> = Vec::new();
        // 这一行是不是同一段话折下来的续行。
        let mut continued = false;
        for atom in atoms(paragraph, room) {
            let atom_width = shown_width(atom);
            if used + atom_width > width && !current.is_empty() {
                let mut carried: Vec<&str> = Vec::new();
                if atom != " " {
                    if starts_with_closer(atom) {
                        // 标点不能顶在行首：把它前面的那个原子一起带到下一行。
                        while let Some(last) = current.pop() {
                            carried.insert(0, last);
                            if last != " " && !starts_with_closer(last) {
                                break;
                            }
                        }
                    }
                    while current.last().is_some_and(|last| ends_with_opener(last)) {
                        carried.extend(current.pop());
                        carried.rotate_right(1);
                    }
                }
                while current.last() == Some(&" ") {
                    current.pop();
                }
                if current.is_empty() {
                    // 这一行只有带不走的东西：放弃避头尾，原样留下。
                    current = std::mem::take(&mut carried);
                }
                lines.push(format!("{lead}{}", current.concat()));
                lead = rest;
                continued = true;
                used = rest_width + carried.iter().map(|atom| shown_width(atom)).sum::<usize>();
                current = carried;
            }
            if atom == " " && current.is_empty() && continued {
                // 续行不以空格开头。
                continue;
            }
            current.push(atom);
            used += atom_width;
        }
        lines.push(format!("{lead}{}", current.concat()));
    }
    if lines.is_empty() {
        lines.push(first.to_owned());
    }
    lines
}

/// 把一段文本切成折行用的原子。比 `room` 格还宽的西文段（长进度条之类）退回逐字切。
fn atoms(text: &str, room: usize) -> Vec<&str> {
    let mut atoms = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        if c == '\u{1b}' {
            // ANSI 颜色码：整段算一个不占位的原子。
            for (index, next) in chars.by_ref() {
                end = index + next.len_utf8();
                if next == 'm' {
                    break;
                }
            }
        } else if c != ' ' && !is_wide(c) {
            while let Some((index, next)) =
                chars.next_if(|(_, next)| *next != ' ' && *next != '\u{1b}' && !is_wide(*next))
            {
                end = index + next.len_utf8();
            }
        }
        let atom = &text[start..end];
        if shown_width(atom) > room {
            atoms.extend(
                atom.char_indices()
                    .map(|(index, c)| &atom[index..index + c.len_utf8()]),
            );
        } else {
            atoms.push(atom);
        }
    }
    atoms
}

/// 以收尾的标点开头：不能放在行首。
fn starts_with_closer(atom: &str) -> bool {
    atom.chars().next().is_some_and(|c| {
        matches!(
            c,
            '，' | '。'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '」'
                | '』'
                | '》'
                | '】'
                | '”'
                | '’'
                | '％'
                | ','
                | '.'
                | ';'
                | ':'
                | '!'
                | '?'
                | ')'
                | ']'
                | '%'
        )
    })
}

/// 以开头的括号、引号结尾：不能留在行尾。
fn ends_with_opener(atom: &str) -> bool {
    atom.chars()
        .next_back()
        .is_some_and(|c| matches!(c, '（' | '「' | '『' | '《' | '【' | '“' | '‘' | '(' | '['))
}

/// 两栏并排：左右各占一屏，中间一条竖线。短的一栏用空行补齐。
pub fn side_by_side(left: &[String], right: &[String]) -> Vec<String> {
    let rows = left.len().max(right.len());
    (0..rows)
        .map(|row| {
            let l = left.get(row).map_or("", String::as_str);
            let r = right.get(row).map_or("", String::as_str);
            format!("{}{GUTTER}{r}", pad_right(l, PANEL_WIDTH))
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// 两屏并排时一行的总宽。
pub const FULL_WIDTH: usize = PANEL_WIDTH * 2 + 3;

/// 横贯 `width` 格的分隔线，开头嵌一个标题。
pub fn rule(title: &str, width: usize) -> String {
    let title = format!("━━ {title} ");
    let fill = width.saturating_sub(shown_width(&title));
    format!("{title}{}", "━".repeat(fill))
}

/// 单屏内的小标题线。
pub fn heading(title: &str) -> String {
    let title = format!("── {title} ");
    let fill = PANEL_WIDTH.saturating_sub(shown_width(&title));
    format!("{title}{}", "─".repeat(fill))
}

/// 进度条：`value / max` 映射到 `cells` 格。
pub fn bar(value: f64, max: f64, cells: usize) -> String {
    let ratio = if max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // 四舍五入到整格；比例在 0~1 之间，乘出来不会越界。
    let filled = ((ratio * cells as f64).round() as usize).min(cells);
    format!("[{}{}]", "█".repeat(filled), "░".repeat(cells - filled))
}

/// 带刻度的进度条：`mark` 所在的那一格没填满时画成 `┊`（比如胜利线）。
pub fn bar_with_mark(value: f64, max: f64, cells: usize, mark: f64) -> String {
    let cell_of = |amount: f64| {
        let ratio = if max > 0.0 {
            (amount / max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // 比例在 0~1 之间，乘出来不会越界。
        ((ratio * cells as f64).round() as usize).min(cells)
    };
    let filled = cell_of(value);
    let mark_cell = cell_of(mark);
    let body: String = (0..cells)
        .map(|cell| {
            if cell < filled {
                '█'
            } else if cell + 1 == mark_cell {
                '┊'
            } else {
                '░'
            }
        })
        .collect();
    format!("[{body}]")
}

/// 迷你曲线：把一串数映射到八档方块。`floor` / `ceiling` 是纵轴的两端。
pub fn sparkline(values: &[f64], floor: f64, ceiling: f64) -> String {
    const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let span = ceiling - floor;
    values
        .iter()
        .map(|value| {
            let ratio = if span > 0.0 {
                ((value - floor) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            // 比例在 0~1 之间，下标落在 0~7。
            LEVELS[((ratio * 7.0).round() as usize).min(7)]
        })
        .collect()
}

/// 带符号的变化量：`+6.7` / `-4.3`，四舍五入后是 0 的写成 `±0`。
pub fn signed(value: f64, decimals: usize) -> String {
    let text = format!("{value:+.decimals$}");
    if text
        .trim_start_matches(['+', '-'])
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        "±0".to_owned()
    } else {
        text
    }
}
