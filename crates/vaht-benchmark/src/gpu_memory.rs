//! How much of the GPU's memory a process has in use.
//!
//! Mesa's drivers say it in `/proc` (drm-usage-stats in the kernel's
//! documentation). NVIDIA's says it through its `nvidia-smi` program alone.

use std::collections::BTreeMap;
use std::process::Command;

use crate::usage::Kibibytes;

/// Returns the GPU memory the process `number` uses, if the driver
/// says.
pub(crate) fn used_by(number: i32) -> Option<Kibibytes> {
    from_descriptors(number).or_else(|| {
        #[expect(
            clippy::disallowed_methods,
            reason = "it prints what it is asked and ends by itself"
        )]
        let output = Command::new("nvidia-smi")
            .args(["-q", "-x"])
            .output()
            .ok()?;
        in_nvidia_listing(&String::from_utf8_lossy(&output.stdout), number)
    })
}

/// Returns what the kernel says of the process's open GPU devices.
fn from_descriptors(number: i32) -> Option<Kibibytes> {
    let texts: Vec<String> = std::fs::read_dir(format!("/proc/{number}/fdinfo"))
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    in_descriptors(texts.iter().map(String::as_str))
}

/// Adds up the video memory in `texts`, one for each open file.
fn in_descriptors<'text>(texts: impl Iterator<Item = &'text str>) -> Option<Kibibytes> {
    // Several files can be of one client, whose memory is counted once.
    let mut by_client = BTreeMap::new();
    for text in texts {
        let field = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
        let memory = field("drm-resident-vram0:")
            .or_else(|| field("drm-resident-vram:"))
            .or_else(|| field("drm-memory-vram:"));
        if let (Some(client), Some(memory)) = (field("drm-client-id:"), memory) {
            by_client.insert(client.trim(), kibibytes(memory)?);
        }
    }
    (!by_client.is_empty()).then(|| by_client.into_values().sum())
}

/// Reads the memory of the process `number` from what `nvidia-smi -q -x` prints.
fn in_nvidia_listing(listing: &str, number: i32) -> Option<Kibibytes> {
    let process = listing
        .split("<process_info>")
        .skip(1)
        .find(|process| element(process, "pid").is_some_and(|pid| pid == number.to_string()))?;
    kibibytes(element(process, "used_memory")?)
}

/// Returns the text of the first element called `name` in `text`.
fn element<'text>(text: &'text str, name: &str) -> Option<&'text str> {
    let (_, after) = text.split_once(&format!("<{name}>"))?;
    let (inside, _) = after.split_once(&format!("</{name}>"))?;
    Some(inside.trim())
}

/// Reads an amount such as `144 MiB`.
fn kibibytes(amount: &str) -> Option<Kibibytes> {
    let mut words = amount.split_whitespace();
    let number: u64 = words.next()?.parse().ok()?;
    match words.next() {
        None => Some(Kibibytes(number / 1024)),
        Some("KiB") => Some(Kibibytes(number)),
        Some("MiB") => Some(Kibibytes(number * 1024)),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_lists_it_by_process() {
        let listing = "<processes><process_info><pid>7</pid><used_memory>2 MiB</used_memory>\
                       </process_info><process_info>\n<pid>42</pid><type>G</type>\
                       <used_memory>144 MiB</used_memory></process_info></processes>";
        assert_eq!(in_nvidia_listing(listing, 42), Some(Kibibytes(144 * 1024)));
        assert_eq!(in_nvidia_listing(listing, 4), None);
    }

    #[test]
    fn files_of_one_client_count_once() {
        let card = "drm-driver:\tamdgpu\ndrm-client-id:\t12\ndrm-memory-vram:\t2048 KiB\n";
        let other = "drm-client-id:\t13\ndrm-resident-vram:\t1 MiB\n";
        assert_eq!(
            in_descriptors([card, card, other].into_iter()),
            Some(Kibibytes(3072))
        );
        assert_eq!(in_descriptors(["pos:\t0\n"].into_iter()), None);
    }
}
