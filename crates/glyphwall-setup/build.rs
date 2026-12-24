//! Puts the release package inside the installer when `GLYPHWALL_PAYLOAD` names it, and gives the
//! program its icon. Without a package the installer takes the programs lying beside it.

use std::io::{self, Cursor, Write};
use std::path::Path;

/// The build script the other programs use as it is.
mod icon {
    include!("../../assets/embed_icon.rs");

    pub fn embed() {
        main();
    }
}

/// The same files in a zip that stores them as they are, and then all of it compressed at once.
fn repack(package: &Path) -> io::Result<Vec<u8>> {
    let mut from = zip::ZipArchive::new(std::fs::File::open(package)?)?;
    let mut plain = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..from.len() {
        let mut file = from.by_index(i)?;
        plain.start_file(file.name().to_owned(), stored)?;
        io::copy(&mut file, &mut plain)?;
    }
    // The x86 filter turns jump targets into something that repeats.
    let mut options = liblzma::stream::LzmaOptions::new_preset(9)?;
    options.dict_size(1 << 25);
    let mut filters = liblzma::stream::Filters::new();
    filters.x86().lzma2(&options);
    let stream = liblzma::stream::Stream::new_stream_encoder(&filters, liblzma::stream::Check::Crc64)?;
    let mut packed = liblzma::write::XzEncoder::new_stream(Vec::new(), stream);
    packed.write_all(&plain.finish()?.into_inner())?;
    packed.finish()
}

fn main() {
    println!("cargo:rerun-if-env-changed=GLYPHWALL_PAYLOAD");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo"));
    let payload = out.join("payload.xz");
    match std::env::var_os("GLYPHWALL_PAYLOAD") {
        Some(package) => {
            println!("cargo:rerun-if-changed={}", package.to_string_lossy());
            let packed = repack(Path::new(&package)).expect("the package named by GLYPHWALL_PAYLOAD");
            std::fs::write(&payload, packed).expect("writable OUT_DIR");
        }
        None => std::fs::write(&payload, b"").expect("writable OUT_DIR"),
    }
    icon::embed();
}
