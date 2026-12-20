#[cfg(all(unix, not(target_os = "macos")))]
pub fn limit_memory(bytes: u64) -> Result<(), String> {
    rlimit::Resource::CORE
        .set(0, 0)
        .map_err(|error| format!("could not disable the reader core dump ({})", error.kind()))?;
    rlimit::Resource::AS
        .set(bytes, bytes)
        .map_err(|error| format!("could not limit the reader memory ({})", error.kind()))
}

#[cfg(target_os = "macos")]
pub fn limit_memory(bytes: u64) -> Result<(), String> {
    static WARNED: std::sync::Once = std::sync::Once::new();
    let _ = rlimit::Resource::CORE.set(0, 0);
    if let Err(error) = rlimit::Resource::AS.set(bytes, bytes) {
        WARNED.call_once(|| {
            eprintln!("could not limit the reader memory ({})", error.kind());
        });
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn limit_memory(_bytes: u64) -> Result<(), String> {
    Ok(())
}
