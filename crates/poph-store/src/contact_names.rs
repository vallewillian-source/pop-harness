use serde_json::{Map, Value, json};

pub const LIMIT_NAME: usize = 200;
pub const LIMIT_ABOUT: usize = 700;
pub const LIMIT_DESCRIPTION: usize = 1_000;
pub const LIMIT_WEBSITES: usize = 3;
pub const LIMIT_WEBSITE: usize = 500;
pub const LIMIT_EMAIL: usize = 320;
pub const LIMIT_CATEGORY: usize = 120;
pub const LIMIT_DETAILS_BYTES: usize = 8 * 1024;

fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    )
}

pub fn clean_text(raw: &str, limit: usize) -> Option<String> {
    let mut clean = String::with_capacity(raw.len());
    let mut pending_space = false;
    for character in raw.chars() {
        if character.is_control() || character.is_whitespace() {
            if !clean.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if is_invisible(character) {
            continue;
        }
        if pending_space {
            clean.push(' ');
            pending_space = false;
        }
        clean.push(character);
    }
    let trimmed = clean.trim_end();
    let cut: String = trimmed.chars().take(limit).collect();
    let cut = cut.trim_end().to_owned();
    (!cut.is_empty()).then_some(cut)
}

pub fn clean_name(raw: &str) -> Option<String> {
    clean_text(raw, LIMIT_NAME)
}

fn fold_character(character: char, output: &mut String) {
    if ('\u{0300}'..='\u{036F}').contains(&character) {
        return;
    }
    match character {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => output.push('a'),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => output.push('c'),
        'ď' | 'đ' => output.push('d'),
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => output.push('e'),
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => output.push('g'),
        'ĥ' | 'ħ' => output.push('h'),
        'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => output.push('i'),
        'ĵ' => output.push('j'),
        'ķ' => output.push('k'),
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => output.push('l'),
        'ñ' | 'ń' | 'ņ' | 'ň' => output.push('n'),
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => output.push('o'),
        'ŕ' | 'ŗ' | 'ř' => output.push('r'),
        'ś' | 'ŝ' | 'ş' | 'š' => output.push('s'),
        'ţ' | 'ť' | 'ŧ' => output.push('t'),
        'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => output.push('u'),
        'ŵ' => output.push('w'),
        'ý' | 'ÿ' | 'ŷ' => output.push('y'),
        'ź' | 'ż' | 'ž' => output.push('z'),
        'æ' => output.push_str("ae"),
        'œ' => output.push_str("oe"),
        'ß' => output.push_str("ss"),
        other => output.push(other),
    }
}

pub fn fold_accents(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    for character in raw.chars() {
        for lowered in character.to_lowercase() {
            fold_character(lowered, &mut output);
        }
    }
    output
}

pub fn normalize_search(raw: &str) -> String {
    let Some(clean) = clean_text(raw, LIMIT_NAME.max(100)) else {
        return String::new();
    };
    fold_accents(&clean)
}

pub fn sort_key_for(name: &str) -> String {
    let Some(clean) = clean_name(name) else {
        return String::new();
    };
    normalize_search(&clean)
}

pub fn letter_for(sort_key: &str) -> String {
    match sort_key.chars().next() {
        Some(character) if character.is_ascii_alphabetic() => {
            character.to_ascii_uppercase().to_string()
        }
        _ => "#".to_owned(),
    }
}

pub fn digits_only(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

pub fn normalize_phone(raw: &str) -> Option<String> {
    let digits = digits_only(raw);
    (!digits.is_empty()).then_some(digits)
}

pub fn normalize_key(raw: &str) -> Option<String> {
    let clean = clean_text(raw, LIMIT_NAME)?;
    Some(clean)
}

pub fn is_excluded_external_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.is_empty()
        || lower.ends_with("@g.us")
        || lower.ends_with("@broadcast")
        || lower.ends_with("@newsletter")
        || lower == "status@broadcast"
        || lower == "0@s.whatsapp.net"
}

pub fn name_is_phone(name: &str, phone: Option<&str>, fallback_key: &str) -> bool {
    let Some(clean) = clean_name(name) else {
        return true;
    };
    if let Some(phone) = phone
        && clean == phone
    {
        return true;
    }
    if clean == fallback_key {
        return true;
    }
    let looks_like_phone = clean.chars().all(|character| {
        character.is_ascii_digit() || matches!(character, ' ' | '+' | '-' | '(' | ')' | '.')
    });
    if !looks_like_phone {
        return false;
    }
    let digits = digits_only(&clean);
    if digits.is_empty() {
        return false;
    }
    if let Some(phone) = phone
        && digits == digits_only(phone)
    {
        return true;
    }
    digits == digits_only(fallback_key) && !digits_only(fallback_key).is_empty()
}

pub fn format_phone(digits: &str) -> String {
    if digits.is_empty() {
        String::new()
    } else if digits.starts_with('+') {
        digits.to_owned()
    } else {
        format!("+{digits}")
    }
}

pub fn channel_display_name(
    address_book_name: Option<&str>,
    business_name: Option<&str>,
    profile_name: Option<&str>,
    phone: Option<&str>,
    external_key: &str,
) -> String {
    if let Some(name) = address_book_name
        && !name_is_phone(name, phone, external_key)
    {
        return name.to_owned();
    }
    if let Some(name) = business_name {
        return name.to_owned();
    }
    if let Some(name) = profile_name {
        return name.to_owned();
    }
    if let Some(phone) = phone.filter(|value| !value.is_empty()) {
        return format_phone(phone);
    }
    external_key.to_owned()
}

pub fn details_are_empty(raw: &str) -> bool {
    matches!(raw.trim(), "" | "{}" | "{\"version\":1}")
}

fn clean_optional(value: Option<&Value>, limit: usize) -> Option<String> {
    value
        .and_then(Value::as_str)
        .and_then(|text| clean_text(text, limit))
}

pub fn sanitize_details(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    let version = object.get("version").and_then(Value::as_i64)?;
    if version != 1 {
        return None;
    }
    let mut clean = Map::new();
    clean.insert("version".to_owned(), json!(1));
    if let Some(about) = clean_optional(object.get("about"), LIMIT_ABOUT) {
        clean.insert("about".to_owned(), Value::String(about));
    }
    if let Some(business) = object.get("business").and_then(Value::as_object) {
        let mut clean_business = Map::new();
        if let Some(email) = clean_optional(business.get("email"), LIMIT_EMAIL) {
            clean_business.insert("email".to_owned(), Value::String(email));
        }
        let websites = match business.get("website") {
            Some(Value::String(single)) => clean_text(single, LIMIT_WEBSITE)
                .map(|clean| vec![clean])
                .unwrap_or_default(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|item| clean_text(item, LIMIT_WEBSITE))
                .take(LIMIT_WEBSITES)
                .collect(),
            _ => Vec::new(),
        };
        if !websites.is_empty() {
            clean_business.insert(
                "website".to_owned(),
                Value::Array(websites.into_iter().map(Value::String).collect()),
            );
        }
        if let Some(description) = clean_optional(business.get("description"), LIMIT_DESCRIPTION) {
            clean_business.insert("description".to_owned(), Value::String(description));
        }
        if let Some(category) = clean_optional(business.get("category"), LIMIT_CATEGORY) {
            clean_business.insert("category".to_owned(), Value::String(category));
        }
        if !clean_business.is_empty() {
            clean.insert("business".to_owned(), Value::Object(clean_business));
        }
    }
    let serialized = Value::Object(clean).to_string();
    (serialized.len() <= LIMIT_DETAILS_BYTES).then_some(serialized)
}
