pub fn limit_memory(bytes: u64) -> Result<(), String> {
    rlimit::Resource::CORE
        .set(0, 0)
        .map_err(|error| format!("could not disable the reader core dump ({})", error.kind()))?;
    rlimit::Resource::AS
        .set(bytes, bytes)
        .map_err(|error| format!("could not limit the reader memory ({})", error.kind()))
}
