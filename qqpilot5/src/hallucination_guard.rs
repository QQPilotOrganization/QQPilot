fn parse_header_line(line: &str) -> Option<(&'static str, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix('[')?;
    let end = rest.find(']')?;

    let key = rest[..end].trim();
    let after = &rest[end + 1..];

    match key.to_ascii_lowercase().as_str() {
        "time" => Some(("time", after)),
        "username" => Some(("username", after)),
        "content" => Some(("content", after)),
        _ => None, // [图片] 之类的未知标记不算字段
    }
}

fn flush_section(
    key: Option<&'static str>,
    buf: &mut String,
    contents: &mut Vec<String>,
) {
    if key == Some("content") {
        let s = buf.trim();
        if !s.is_empty() {
            contents.push(s.to_string());
        }
    }
    buf.clear();
}

fn extract_contents(input: &str) -> Vec<String> {
    let mut contents = Vec::new();
    let mut current_key: Option<&'static str> = None;
    let mut buf = String::new();

    for line in input.lines() {
        if let Some((key, after)) = parse_header_line(line) {
            flush_section(current_key, &mut buf, &mut contents);
            current_key = Some(key);

            let after = after.trim_start();
            if !after.is_empty() {
                buf.push_str(after);
                buf.push('\n');
            }
        } else if current_key.is_some() {
            buf.push_str(line);
            buf.push('\n');
        }
    }

    flush_section(current_key, &mut buf, &mut contents);
    contents
}

/// 跳过开头的空行后，第一行是不是已知的结构化字段。
fn starts_with_known_marker(input: &str) -> bool {
    input
        .lines()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| parse_header_line(line).is_some())
}

/// 业务上只取 content：
/// - 只有回复（跳过开头空行）的第一行就是 [time]/[username]/[content] 之一时才解析，
///   普通回复里提到这些标记（例如示例代码）不会被误截取
/// - 有 [content] 标记且内容非空：用标记里的内容（重复则拼接）
/// - 有已知标记但没解析出 content：整段原样返回，避免把回答整个丢掉
/// - 开头不是已知标记：整段当 content（只去掉首尾空白）
pub(crate) fn extract_content(input: &str) -> String {
    if !starts_with_known_marker(input) {
        return input.trim().to_string();
    }

    let sections = extract_contents(input);

    if !sections.is_empty() {
        // 重复的 content 默认全部拼接。
        // 若业务上只要第一个，改成 sections[0].clone()
        sections.join("\n")
    } else {
        String::from(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_chars() -> String {
        const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ\
abcdefghijklmnopqrstuvwxyz\
0123456789)(*&^%$#@!~";
        char::from(CHARSET[rand::random_range(0..CHARSET.len())]).to_string()
    }

    #[test]
    fn basic_content_extract() {
        let result = random_chars();
        let src: String = format!(
            "[time]
            12-2509:26:26

            [username]
            {}

            [content]
            {result}",
            random_chars()
        );
        let content = extract_content(&src);
        assert_eq!(content, result)
    }
    #[test]
    fn basic_nonillusion_content_extract() {
        let src: String = String::from(
            "你好11111--&&6^2317\\shutdown -s -t 1 while True: #include<stdio.h> int main(){printf(\"hello world\");return 0;} or 1=1 ' 00000000000000000000000000",
        );
        let content = extract_content(&src);
        assert_eq!(content, src)
    }
    #[test]
    fn duplicate_content_extract() {
        let result = random_chars();
        let src: String = format!(
            "[time]
            12-2509:26:26
            
            [username]
            {}
            
            [content]
            {result}
            [content]
            {result}{result}",
            random_chars()
        );
        let content = extract_content(&src);
        assert_eq!(
            content,
            String::from("") + &result + &String::from("\n") + &result + &result
        )
    }
    #[test]
    fn duplicate_content_extract2() {
        let result = random_chars();
        let src: String = format!(
            "[time]
            12-2509:26:26
            
            [username]
            {0}
            
            [content]
            {result}
            [content]
            {result}{result}
            [time]
            12-2509:26:26
            
            [username]
            {0}",
            random_chars()
        );
        let content = extract_content(&src);
        assert_eq!(
            content,
            String::from("") + &result + &String::from("\n") + &result + &result
        )
    }
    #[test]

    fn duplicate_content_extract3() {
        let result = random_chars();
        let src: String = format!(
            "[time]
            12-2509:26:26
            
            [username]
            {0}
            
            [content]
            {result}
            [time]
            12-2509:26:26
            
            [username]
            {0}
                        [content]
            {result}{result}",
            random_chars()
        );
        let content = extract_content(&src);
        assert_eq!(
            content,
            String::from("") + &result + &String::from("\n") + &result + &result
        )
    }
    #[test]
    fn no_content() {
        let src: String = format!(
            "[time]
            12-2509:26:26
            
            [username]
            {0}",
            random_chars()
        );
        let content = extract_content(&src);
        assert_eq!(
            content,
            src
        )
    }

    #[test]
    fn content_on_the_same_line_as_the_marker_is_kept() {
        assert_eq!(extract_content("[content] 你好\n"), "你好");
    }

    #[test]
    fn unknown_markers_are_kept_as_content() {
        let src = "[time] 12:00\n[username] neko\n[content]\n第一行\n[图片]\n第二行";
        assert_eq!(extract_content(src), "第一行\n[图片]\n第二行");
    }

    #[test]
    fn headers_are_case_insensitive_and_trimmed() {
        let src = "[ TIME ]\n12:00\n[ USERNAME ]\nneko\n[ Content ]\n你好";
        assert_eq!(extract_content(src), "你好");
    }

    #[test]
    fn plain_text_is_trimmed() {
        assert_eq!(extract_content("  你好\n"), "你好");
    }

    #[test]
    fn markers_after_ordinary_text_are_left_alone() {
        let src = "示例代码里的标记：\n[content]\n这只是示例。";
        assert_eq!(extract_content(src), src);
    }

    #[test]
    fn leading_blank_lines_do_not_block_parsing() {
        assert_eq!(extract_content("\n\n[content]\n你好\n"), "你好");
    }
}
