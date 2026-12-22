pub mod background;
pub mod flags;
pub mod geometry;
pub mod guards;
pub mod local;
pub mod locale;
pub mod notifications;
pub mod probe;
pub mod product;
pub mod settings;
pub mod shell;
pub mod url;
pub mod user_agent;

pub fn scaffold_marker() -> u32 {
    42
}

#[cfg(test)]
mod tests {
    use super::scaffold_marker;

    #[test]
    fn scaffold_marker_is_stable() {
        assert_eq!(scaffold_marker(), 42);
    }
}
