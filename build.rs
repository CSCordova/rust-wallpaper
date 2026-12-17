use std::{env, fs, path::PathBuf};

fn header(data_size: u32, resource_type: u16, name: u16, flags: u16) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend(data_size.to_le_bytes());
    bytes.extend(32u32.to_le_bytes());
    for value in [0xffff, resource_type, 0xffff, name] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(0u32.to_le_bytes()); // DataVersion
    bytes.extend(flags.to_le_bytes());
    bytes.extend(0u16.to_le_bytes()); // Language-neutral
    bytes.extend(0u32.to_le_bytes()); // Version
    bytes.extend(0u32.to_le_bytes()); // Characteristics
    bytes
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/app.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // A .res file needs no external resource compiler. LLD embeds RT_MANIFEST
    // directly, including Windows awareness required for layered child HWNDs.
    let manifest = fs::read("app.manifest").expect("read Windows manifest");
    let mut resource = header(0, 0, 0, 0);
    resource.extend(header(manifest.len() as u32, 24, 1, 0x1030));
    resource.extend(manifest);
    resource.resize(resource.len().next_multiple_of(4), 0);

    // Embed the ICO as native RT_ICON images plus an RT_GROUP_ICON directory.
    // Explorer, the taskbar and the tray can select the best size without a
    // loose icon file or a resource compiler installed on the user's machine.
    let ico = fs::read("assets/app.ico").expect("read application icon");
    assert_eq!(&ico[..4], &[0, 0, 1, 0], "invalid ICO header");
    let count = u16::from_le_bytes(ico[4..6].try_into().unwrap());
    let mut group = ico[..6].to_vec();
    for index in 0..count {
        let entry = &ico[6 + index as usize * 16..6 + (index as usize + 1) * 16];
        let length = u32::from_le_bytes(entry[8..12].try_into().unwrap());
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let id = index + 1;
        resource.extend(header(length, 3, id, 0x1030));
        resource.extend(&ico[offset..offset + length as usize]);
        resource.resize(resource.len().next_multiple_of(4), 0);
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource.extend(header(group.len() as u32, 14, 1, 0x1030));
    resource.extend(group);
    resource.resize(resource.len().next_multiple_of(4), 0);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("ur-wallpaper.res");
    fs::write(&path, resource).expect("write manifest resource");
    println!("cargo:rustc-link-arg-bin=ur-wallpaper={}", path.display());
    println!("cargo:rustc-link-arg-examples={}", path.display());
}
