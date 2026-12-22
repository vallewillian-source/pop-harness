use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlagValue {
    pub present: bool,
    pub value: Option<String>,
}

pub fn parse_flag_value(argv: &[String], flag: &str) -> FlagValue {
    let prefix = format!("{flag}=");
    for (index, token) in argv.iter().enumerate() {
        if token == flag {
            let next = argv.get(index + 1);
            match next {
                None => {
                    return FlagValue {
                        present: true,
                        value: None,
                    };
                }
                Some(value) if value.starts_with("--") => {
                    return FlagValue {
                        present: true,
                        value: None,
                    };
                }
                Some(value) => {
                    return FlagValue {
                        present: true,
                        value: Some(value.clone()),
                    };
                }
            }
        }
        if let Some(value) = token.strip_prefix(&prefix) {
            return FlagValue {
                present: true,
                value: Some(value.to_string()),
            };
        }
    }
    FlagValue {
        present: false,
        value: None,
    }
}

fn parse_pop_dir_arg(argv: &[String], flag: &str) -> Option<PathBuf> {
    let parsed = parse_flag_value(argv, flag);
    if !parsed.present {
        return None;
    }
    let value = parsed.value?;
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(crate::product::absolute_path(std::path::Path::new(trimmed)))
}

pub fn parse_pop_user_data_arg(argv: &[String]) -> Option<PathBuf> {
    parse_pop_dir_arg(argv, "--pop-user-data")
}

pub fn parse_pop_server_data_arg(argv: &[String]) -> Option<PathBuf> {
    parse_pop_dir_arg(argv, "--pop-server-data")
}

pub fn parse_pop_product_arg(argv: &[String]) -> Option<PathBuf> {
    let parsed = parse_flag_value(argv, "--pop-product");
    if !parsed.present {
        return None;
    }
    let value = parsed.value?;
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(crate::product::absolute_path(std::path::Path::new(trimmed)))
}
