//! Print private profile rows for locally replayed shader containers.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().and_then(|s| s.into_string().ok())
        .ok_or("usage: wave_profile <collector|widen|keep-branches> <DXBC file>...")?;
    let mut rows = Vec::new();
    for path in args {
        let bytes = std::fs::read(&path)?;
        let row = victory_shader::wave_profile::describe(&mode, &bytes)
            .map_err(|e| format!("{}: {e}", std::path::Path::new(&path).display()))?;
        rows.push(row);
    }
    if rows.is_empty() { return Err("provide at least one local DXBC file".into()); }
    println!("{}", rows.join("\n"));
    Ok(())
}
