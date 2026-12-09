//! LLM 写出来的文本的通用整理：与玩法无关、各模块的草稿层共用的那一部分。

/// 汉字（含扩展 A 区）。
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

/// 半角标点对应的全角写法。
fn fullwidth(c: char) -> Option<char> {
    match c {
        ',' => Some('，'),
        ':' => Some('：'),
        ';' => Some('；'),
        '!' => Some('！'),
        '?' => Some('？'),
        _ => None,
    }
}

/// 把中文里混进来的半角标点（`, : ; ! ?`）换成全角。
///
/// 真实 LLM 偶尔整段回包都用半角标点写中文（“《星环财经》:锈铁荒漠冻成冰球,温度跌到-62.1C”），
/// 实测约 4% 的回合，和提示词怎么写无关，所以由 Code 统一换掉。两种情况不动：
/// - 文本里没有汉字（英文事实、菌株 ID）；
/// - 夹在两个数字之间的逗号和冒号（“1,200”“12:30”）。
///
/// 换成全角之后，紧跟着的一个半角空格一并去掉。
pub fn fullwidth_punctuation(text: String) -> String {
    let has_halfwidth = text.chars().any(|c| fullwidth(c).is_some());
    if !has_halfwidth || !text.chars().any(is_cjk) {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut previous: Option<char> = None;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let next = rest.peek().copied();
        let between_digits = matches!(c, ',' | ':')
            && previous.is_some_and(|p| p.is_ascii_digit())
            && next.is_some_and(|n| n.is_ascii_digit());
        match fullwidth(c) {
            Some(wide) if !between_digits => {
                out.push(wide);
                if next == Some(' ') {
                    rest.next();
                }
            }
            _ => out.push(c),
        }
        previous = Some(c);
    }
    out
}
