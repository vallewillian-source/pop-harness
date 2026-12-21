pub mod local;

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
