fn main() {
    println!("cargo:rerun-if-changed=src/shaders/mesh.wgsl");
    let src = std::fs::read_to_string("src/shaders/mesh.wgsl").expect("mesh.wgsl");
    let module = naga::front::wgsl::parse_str(&src).expect("WGSL parse failed");
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::PUSH_CONSTANT,
    );
    let info = validator.validate(&module).expect("WGSL validate failed");
    let mut options = naga::back::spv::Options::default();
    options.lang_version = (1, 3);
    options.flags = naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE;
    let words =
        naga::back::spv::write_vec(&module, &info, &options, None).expect("SPIR-V emit failed");
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("mesh.spv");
    std::fs::write(out, bytes).expect("write mesh.spv");
}
