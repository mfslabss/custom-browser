//! What kind of file a download is: a table of file types in use since 2022, by
//! extension, with each one's MIME type, a short label, how it can be previewed and
//! whether opening it can run code.
//!
//! The table never limits what can be downloaded: any file downloads, whatever its type.
//! It is only used to name files that arrive without an extension, to pick a preview, and
//! to warn before opening programs and scripts.

/// How the Downloads panel can show a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A picture the browser can decode itself.
    Image,
    /// Text, code, data or markup, shown as text.
    Text,
    /// A ZIP-based file (ZIP, Office documents, EPUB, APK...): its contents are listed and,
    /// for documents, their text shown.
    Zip,
    /// A PDF: its page count and title are shown (no rendering).
    Pdf,
    /// MP4-family video, audio and HEIC/AVIF pictures: size or length is shown.
    Media,
    /// A file card with its details only.
    Card,
}

/// Broad kind of file, for the label and the icon letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Image,
    Video,
    Audio,
    Document,
    Text,
    Code,
    Data,
    Archive,
    DiskImage,
    Program,
    Script,
    Font,
    Model,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Document => "Document",
            Self::Text => "Text",
            Self::Code => "Code",
            Self::Data => "Data",
            Self::Archive => "Archive",
            Self::DiskImage => "Disk image",
            Self::Program => "Program",
            Self::Script => "Script",
            Self::Font => "Font",
            Self::Model => "3D model",
        }
    }
}

/// One file type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub ext: &'static str,
    pub mime: &'static str,
    pub group: Group,
    pub look: Look,
    /// Opening it can run code (a program, a script, an installer, a document with macros,
    /// or a disk image that may hold programs).
    pub risky: bool,
}

const fn k(ext: &'static str, mime: &'static str, group: Group, look: Look, risky: bool) -> Kind {
    Kind {
        ext,
        mime,
        group,
        look,
        risky,
    }
}

use Group as G;
use Look as L;

/// The file types, by lowercase extension. Where one MIME type has several extensions, the
/// usual one comes first (it is the one used to name files that arrive without one).
pub const KINDS: &[Kind] = &[
    // Pictures the browser decodes.
    k("png", "image/png", G::Image, L::Image, false),
    k("jpg", "image/jpeg", G::Image, L::Image, false),
    k("jpeg", "image/jpeg", G::Image, L::Image, false),
    k("jfif", "image/jpeg", G::Image, L::Image, false),
    k("gif", "image/gif", G::Image, L::Image, false),
    k("webp", "image/webp", G::Image, L::Image, false),
    k("bmp", "image/bmp", G::Image, L::Image, false),
    k("ico", "image/x-icon", G::Image, L::Image, false),
    k("tif", "image/tiff", G::Image, L::Image, false),
    k("tiff", "image/tiff", G::Image, L::Image, false),
    k("qoi", "image/qoi", G::Image, L::Image, false),
    k("tga", "image/x-tga", G::Image, L::Image, false),
    k("exr", "image/x-exr", G::Image, L::Image, false),
    k("hdr", "image/vnd.radiance", G::Image, L::Image, false),
    k("pnm", "image/x-portable-anymap", G::Image, L::Image, false),
    k("ppm", "image/x-portable-pixmap", G::Image, L::Image, false),
    k("pgm", "image/x-portable-graymap", G::Image, L::Image, false),
    k("pbm", "image/x-portable-bitmap", G::Image, L::Image, false),
    k("dds", "image/vnd-ms.dds", G::Image, L::Image, false),
    k("ff", "image/x-farbfeld", G::Image, L::Image, false),
    // Pictures shown as text or by their size only.
    k("svg", "image/svg+xml", G::Image, L::Text, false),
    k("avif", "image/avif", G::Image, L::Media, false),
    k("heic", "image/heic", G::Image, L::Media, false),
    k("heif", "image/heif", G::Image, L::Media, false),
    k("jxl", "image/jxl", G::Image, L::Card, false),
    k("psd", "image/vnd.adobe.photoshop", G::Image, L::Card, false),
    k("raw", "image/x-raw", G::Image, L::Card, false),
    k("dng", "image/x-adobe-dng", G::Image, L::Card, false),
    k("cr2", "image/x-canon-cr2", G::Image, L::Card, false),
    k("cr3", "image/x-canon-cr3", G::Image, L::Card, false),
    k("nef", "image/x-nikon-nef", G::Image, L::Card, false),
    k("arw", "image/x-sony-arw", G::Image, L::Card, false),
    k("xcf", "image/x-xcf", G::Image, L::Card, false),
    k("ai", "application/postscript", G::Image, L::Card, false),
    k("eps", "application/postscript", G::Image, L::Card, false),
    // Video.
    k("mp4", "video/mp4", G::Video, L::Media, false),
    k("m4v", "video/x-m4v", G::Video, L::Media, false),
    k("mov", "video/quicktime", G::Video, L::Media, false),
    k("3gp", "video/3gpp", G::Video, L::Media, false),
    k("mkv", "video/x-matroska", G::Video, L::Card, false),
    k("webm", "video/webm", G::Video, L::Card, false),
    k("avi", "video/x-msvideo", G::Video, L::Card, false),
    k("wmv", "video/x-ms-wmv", G::Video, L::Card, false),
    k("flv", "video/x-flv", G::Video, L::Card, false),
    k("mpg", "video/mpeg", G::Video, L::Card, false),
    k("mpeg", "video/mpeg", G::Video, L::Card, false),
    k("ts", "video/mp2t", G::Video, L::Card, false),
    k("m2ts", "video/mp2t", G::Video, L::Card, false),
    k("ogv", "video/ogg", G::Video, L::Card, false),
    k(
        "m3u8",
        "application/vnd.apple.mpegurl",
        G::Video,
        L::Text,
        false,
    ),
    // Audio.
    k("mp3", "audio/mpeg", G::Audio, L::Card, false),
    k("m4a", "audio/mp4", G::Audio, L::Media, false),
    k("aac", "audio/aac", G::Audio, L::Card, false),
    k("wav", "audio/wav", G::Audio, L::Card, false),
    k("flac", "audio/flac", G::Audio, L::Card, false),
    k("ogg", "audio/ogg", G::Audio, L::Card, false),
    k("oga", "audio/ogg", G::Audio, L::Card, false),
    k("opus", "audio/opus", G::Audio, L::Card, false),
    k("wma", "audio/x-ms-wma", G::Audio, L::Card, false),
    k("aiff", "audio/aiff", G::Audio, L::Card, false),
    k("mid", "audio/midi", G::Audio, L::Card, false),
    k("midi", "audio/midi", G::Audio, L::Card, false),
    k("amr", "audio/amr", G::Audio, L::Card, false),
    // Documents.
    k("pdf", "application/pdf", G::Document, L::Pdf, false),
    k(
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "docm",
        "application/vnd.ms-word.document.macroenabled.12",
        G::Document,
        L::Zip,
        true,
    ),
    k(
        "xlsm",
        "application/vnd.ms-excel.sheet.macroenabled.12",
        G::Document,
        L::Zip,
        true,
    ),
    k(
        "pptm",
        "application/vnd.ms-powerpoint.presentation.macroenabled.12",
        G::Document,
        L::Zip,
        true,
    ),
    k("doc", "application/msword", G::Document, L::Card, false),
    k(
        "xls",
        "application/vnd.ms-excel",
        G::Document,
        L::Card,
        false,
    ),
    k(
        "ppt",
        "application/vnd.ms-powerpoint",
        G::Document,
        L::Card,
        false,
    ),
    k(
        "odt",
        "application/vnd.oasis.opendocument.text",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "ods",
        "application/vnd.oasis.opendocument.spreadsheet",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "odp",
        "application/vnd.oasis.opendocument.presentation",
        G::Document,
        L::Zip,
        false,
    ),
    k("rtf", "application/rtf", G::Document, L::Text, false),
    k("epub", "application/epub+zip", G::Document, L::Zip, false),
    k(
        "mobi",
        "application/x-mobipocket-ebook",
        G::Document,
        L::Card,
        false,
    ),
    k(
        "azw3",
        "application/vnd.amazon.ebook",
        G::Document,
        L::Card,
        false,
    ),
    k(
        "cbz",
        "application/vnd.comicbook+zip",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "cbr",
        "application/vnd.comicbook-rar",
        G::Document,
        L::Card,
        false,
    ),
    k("xps", "application/oxps", G::Document, L::Zip, false),
    k("oxps", "application/oxps", G::Document, L::Zip, false),
    k(
        "pages",
        "application/vnd.apple.pages",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "numbers",
        "application/vnd.apple.numbers",
        G::Document,
        L::Zip,
        false,
    ),
    k(
        "key",
        "application/vnd.apple.keynote",
        G::Document,
        L::Zip,
        false,
    ),
    k("one", "application/onenote", G::Document, L::Card, false),
    k("eml", "message/rfc822", G::Document, L::Text, false),
    k(
        "msg",
        "application/vnd.ms-outlook",
        G::Document,
        L::Card,
        false,
    ),
    k("ics", "text/calendar", G::Document, L::Text, false),
    k("vcf", "text/vcard", G::Document, L::Text, false),
    // Plain text and markup.
    k("txt", "text/plain", G::Text, L::Text, false),
    k("md", "text/markdown", G::Text, L::Text, false),
    k("markdown", "text/markdown", G::Text, L::Text, false),
    k("log", "text/plain", G::Text, L::Text, false),
    k("csv", "text/csv", G::Data, L::Text, false),
    k("tsv", "text/tab-separated-values", G::Data, L::Text, false),
    k("html", "text/html", G::Code, L::Text, false),
    k("htm", "text/html", G::Code, L::Text, false),
    k("xhtml", "application/xhtml+xml", G::Code, L::Text, false),
    k("xml", "application/xml", G::Data, L::Text, false),
    k("srt", "application/x-subrip", G::Text, L::Text, false),
    k("vtt", "text/vtt", G::Text, L::Text, false),
    k("ass", "text/x-ssa", G::Text, L::Text, false),
    k("tex", "application/x-tex", G::Text, L::Text, false),
    k("bib", "text/x-bibtex", G::Text, L::Text, false),
    k("rst", "text/x-rst", G::Text, L::Text, false),
    k("adoc", "text/asciidoc", G::Text, L::Text, false),
    k("org", "text/x-org", G::Text, L::Text, false),
    // Data and settings.
    k("json", "application/json", G::Data, L::Text, false),
    k("jsonl", "application/jsonl", G::Data, L::Text, false),
    k("ndjson", "application/x-ndjson", G::Data, L::Text, false),
    k("geojson", "application/geo+json", G::Data, L::Text, false),
    k("yaml", "application/yaml", G::Data, L::Text, false),
    k("yml", "application/yaml", G::Data, L::Text, false),
    k("toml", "application/toml", G::Data, L::Text, false),
    k("ini", "text/plain", G::Data, L::Text, false),
    k("cfg", "text/plain", G::Data, L::Text, false),
    k("conf", "text/plain", G::Data, L::Text, false),
    k("env", "text/plain", G::Data, L::Text, false),
    k("ipynb", "application/x-ipynb+json", G::Code, L::Text, false),
    k("sql", "application/sql", G::Code, L::Text, false),
    k("gpx", "application/gpx+xml", G::Data, L::Text, false),
    k(
        "kml",
        "application/vnd.google-earth.kml+xml",
        G::Data,
        L::Text,
        false,
    ),
    k(
        "kmz",
        "application/vnd.google-earth.kmz",
        G::Data,
        L::Zip,
        false,
    ),
    k(
        "parquet",
        "application/vnd.apache.parquet",
        G::Data,
        L::Card,
        false,
    ),
    k("avro", "application/avro", G::Data, L::Card, false),
    k("sqlite", "application/vnd.sqlite3", G::Data, L::Card, false),
    k("db", "application/octet-stream", G::Data, L::Card, false),
    k(
        "safetensors",
        "application/octet-stream",
        G::Data,
        L::Card,
        false,
    ),
    k("gguf", "application/octet-stream", G::Data, L::Card, false),
    k("onnx", "application/octet-stream", G::Data, L::Card, false),
    k("pt", "application/octet-stream", G::Data, L::Card, false),
    k("npy", "application/octet-stream", G::Data, L::Card, false),
    k(
        "torrent",
        "application/x-bittorrent",
        G::Data,
        L::Card,
        false,
    ),
    k("pem", "application/x-pem-file", G::Data, L::Text, false),
    k("crt", "application/x-x509-ca-cert", G::Data, L::Card, false),
    k("cer", "application/pkix-cert", G::Data, L::Card, false),
    k("asc", "application/pgp-signature", G::Data, L::Text, false),
    k("sig", "application/pgp-signature", G::Data, L::Card, false),
    k("sha256", "text/plain", G::Data, L::Text, false),
    // Source code (opening these in an editor is harmless; see the scripts below).
    k("css", "text/css", G::Code, L::Text, false),
    k("mjs", "text/javascript", G::Code, L::Text, false),
    k("tsx", "text/plain", G::Code, L::Text, false),
    k("jsx", "text/plain", G::Code, L::Text, false),
    k("c", "text/x-c", G::Code, L::Text, false),
    k("h", "text/x-c", G::Code, L::Text, false),
    k("cpp", "text/x-c++", G::Code, L::Text, false),
    k("hpp", "text/x-c++", G::Code, L::Text, false),
    k("cs", "text/x-csharp", G::Code, L::Text, false),
    k("java", "text/x-java", G::Code, L::Text, false),
    k("kt", "text/x-kotlin", G::Code, L::Text, false),
    k("swift", "text/x-swift", G::Code, L::Text, false),
    k("go", "text/x-go", G::Code, L::Text, false),
    k("rs", "text/x-rust", G::Code, L::Text, false),
    k("zig", "text/plain", G::Code, L::Text, false),
    k("dart", "text/plain", G::Code, L::Text, false),
    k("lua", "text/x-lua", G::Code, L::Text, false),
    k("r", "text/plain", G::Code, L::Text, false),
    k("wasm", "application/wasm", G::Code, L::Card, false),
    k("patch", "text/x-diff", G::Code, L::Text, false),
    k("diff", "text/x-diff", G::Code, L::Text, false),
    // Archives.
    k("zip", "application/zip", G::Archive, L::Zip, false),
    k(
        "7z",
        "application/x-7z-compressed",
        G::Archive,
        L::Card,
        false,
    ),
    k("rar", "application/vnd.rar", G::Archive, L::Card, false),
    k("tar", "application/x-tar", G::Archive, L::Card, false),
    k("gz", "application/gzip", G::Archive, L::Card, false),
    k("tgz", "application/gzip", G::Archive, L::Card, false),
    k("bz2", "application/x-bzip2", G::Archive, L::Card, false),
    k("xz", "application/x-xz", G::Archive, L::Card, false),
    k("zst", "application/zstd", G::Archive, L::Card, false),
    k("lz4", "application/x-lz4", G::Archive, L::Card, false),
    k(
        "cab",
        "application/vnd.ms-cab-compressed",
        G::Archive,
        L::Card,
        false,
    ),
    k("whl", "application/zip", G::Archive, L::Zip, false),
    k("nupkg", "application/zip", G::Archive, L::Zip, false),
    k("vsix", "application/zip", G::Archive, L::Zip, false),
    k("xpi", "application/x-xpinstall", G::Archive, L::Zip, false),
    k(
        "crx",
        "application/x-chrome-extension",
        G::Archive,
        L::Zip,
        false,
    ),
    // Disk images: opening one shows its files, which may include programs.
    k(
        "iso",
        "application/x-iso9660-image",
        G::DiskImage,
        L::Card,
        true,
    ),
    k(
        "img",
        "application/octet-stream",
        G::DiskImage,
        L::Card,
        true,
    ),
    k("vhd", "application/x-vhd", G::DiskImage, L::Card, true),
    k("vhdx", "application/x-vhdx", G::DiskImage, L::Card, true),
    k(
        "dmg",
        "application/x-apple-diskimage",
        G::DiskImage,
        L::Card,
        true,
    ),
    k(
        "qcow2",
        "application/octet-stream",
        G::DiskImage,
        L::Card,
        false,
    ),
    k(
        "vmdk",
        "application/octet-stream",
        G::DiskImage,
        L::Card,
        false,
    ),
    // Programs and installers.
    k(
        "exe",
        "application/vnd.microsoft.portable-executable",
        G::Program,
        L::Card,
        true,
    ),
    k("msi", "application/x-msi", G::Program, L::Card, true),
    k("msix", "application/msix", G::Program, L::Zip, true),
    k(
        "msixbundle",
        "application/msixbundle",
        G::Program,
        L::Zip,
        true,
    ),
    k("appx", "application/appx", G::Program, L::Zip, true),
    k(
        "appxbundle",
        "application/appxbundle",
        G::Program,
        L::Zip,
        true,
    ),
    k(
        "appinstaller",
        "application/appinstaller",
        G::Program,
        L::Text,
        true,
    ),
    k("msp", "application/octet-stream", G::Program, L::Card, true),
    k("com", "application/octet-stream", G::Program, L::Card, true),
    k("scr", "application/octet-stream", G::Program, L::Card, true),
    k("pif", "application/octet-stream", G::Program, L::Card, true),
    k("cpl", "application/octet-stream", G::Program, L::Card, true),
    k("dll", "application/octet-stream", G::Program, L::Card, true),
    k("sys", "application/octet-stream", G::Program, L::Card, true),
    k("ocx", "application/octet-stream", G::Program, L::Card, true),
    k(
        "lnk",
        "application/x-ms-shortcut",
        G::Program,
        L::Card,
        true,
    ),
    k(
        "application",
        "application/x-ms-application",
        G::Program,
        L::Card,
        true,
    ),
    k(
        "appref-ms",
        "application/octet-stream",
        G::Program,
        L::Card,
        true,
    ),
    k(
        "gadget",
        "application/octet-stream",
        G::Program,
        L::Card,
        true,
    ),
    k("msc", "application/octet-stream", G::Program, L::Card, true),
    k("jar", "application/java-archive", G::Program, L::Zip, true),
    k(
        "apk",
        "application/vnd.android.package-archive",
        G::Program,
        L::Zip,
        true,
    ),
    k("xapk", "application/octet-stream", G::Program, L::Zip, true),
    k("aab", "application/octet-stream", G::Program, L::Zip, true),
    k("ipa", "application/octet-stream", G::Program, L::Zip, true),
    k("pkg", "application/octet-stream", G::Program, L::Card, true),
    k(
        "mpkg",
        "application/octet-stream",
        G::Program,
        L::Card,
        true,
    ),
    k("app", "application/octet-stream", G::Program, L::Card, true),
    k(
        "deb",
        "application/vnd.debian.binary-package",
        G::Program,
        L::Card,
        true,
    ),
    k("rpm", "application/x-rpm", G::Program, L::Card, true),
    k(
        "appimage",
        "application/vnd.appimage",
        G::Program,
        L::Card,
        true,
    ),
    k("snap", "application/vnd.snap", G::Program, L::Card, true),
    k(
        "flatpak",
        "application/vnd.flatpak",
        G::Program,
        L::Card,
        true,
    ),
    k(
        "flatpakref",
        "application/vnd.flatpak.ref",
        G::Program,
        L::Text,
        true,
    ),
    k("run", "application/octet-stream", G::Program, L::Card, true),
    k("bin", "application/octet-stream", G::Data, L::Card, false),
    k("elf", "application/x-elf", G::Program, L::Card, true),
    // Scripts: opening them runs them on some systems, so they are treated like programs.
    k("bat", "application/x-bat", G::Script, L::Text, true),
    k("cmd", "application/x-bat", G::Script, L::Text, true),
    k("ps1", "text/plain", G::Script, L::Text, true),
    k("psm1", "text/plain", G::Script, L::Text, true),
    k("vbs", "text/vbscript", G::Script, L::Text, true),
    k("vbe", "text/vbscript", G::Script, L::Card, true),
    k("js", "text/javascript", G::Script, L::Text, true),
    k("jse", "text/javascript", G::Script, L::Card, true),
    k("wsf", "text/xml", G::Script, L::Text, true),
    k("wsh", "text/plain", G::Script, L::Text, true),
    k("hta", "application/hta", G::Script, L::Text, true),
    k("reg", "text/plain", G::Script, L::Text, true),
    k("inf", "text/plain", G::Script, L::Text, true),
    k("scf", "text/plain", G::Script, L::Text, true),
    k(
        "url",
        "application/internet-shortcut",
        G::Script,
        L::Text,
        true,
    ),
    k("sh", "application/x-sh", G::Script, L::Text, true),
    k("bash", "application/x-sh", G::Script, L::Text, true),
    k("zsh", "application/x-sh", G::Script, L::Text, true),
    k("command", "application/x-sh", G::Script, L::Text, true),
    k("py", "text/x-python", G::Script, L::Text, true),
    k("pyw", "text/x-python", G::Script, L::Text, true),
    k("pl", "text/x-perl", G::Script, L::Text, true),
    k("rb", "text/x-ruby", G::Script, L::Text, true),
    k("php", "application/x-httpd-php", G::Script, L::Text, true),
    k("applescript", "text/plain", G::Script, L::Text, true),
    k("scpt", "application/octet-stream", G::Script, L::Card, true),
    k(
        "workflow",
        "application/octet-stream",
        G::Script,
        L::Card,
        true,
    ),
    k("desktop", "application/x-desktop", G::Script, L::Text, true),
    // Fonts.
    k("ttf", "font/ttf", G::Font, L::Card, false),
    k("otf", "font/otf", G::Font, L::Card, false),
    k("woff", "font/woff", G::Font, L::Card, false),
    k("woff2", "font/woff2", G::Font, L::Card, false),
    // 3D and design.
    k("glb", "model/gltf-binary", G::Model, L::Card, false),
    k("gltf", "model/gltf+json", G::Model, L::Text, false),
    k("obj", "model/obj", G::Model, L::Text, false),
    k("stl", "model/stl", G::Model, L::Card, false),
    k("fbx", "application/octet-stream", G::Model, L::Card, false),
    k("usdz", "model/vnd.usdz+zip", G::Model, L::Zip, false),
    k("3mf", "model/3mf", G::Model, L::Zip, false),
    k("blend", "application/x-blender", G::Model, L::Card, false),
    k("step", "model/step", G::Model, L::Text, false),
    k("stp", "model/step", G::Model, L::Text, false),
    k("dwg", "image/vnd.dwg", G::Model, L::Card, false),
    k("dxf", "image/vnd.dxf", G::Model, L::Text, false),
    k("fig", "application/octet-stream", G::Model, L::Card, false),
    k(
        "sketch",
        "application/octet-stream",
        G::Model,
        L::Zip,
        false,
    ),
];

/// The kind of file for a file name, by its extension (any letter case).
pub fn by_name(name: &str) -> Option<&'static Kind> {
    let ext = extension(name)?;
    KINDS.iter().find(|k| k.ext == ext)
}

/// The usual extension (without the dot) for a MIME type, if it is a known one.
pub fn ext_for_mime(mime: &str) -> Option<&'static str> {
    let mime = essence(mime);
    if mime.is_empty() || mime == "application/octet-stream" {
        return None;
    }
    // A few common aliases.
    let mime = match mime.as_str() {
        "image/jpg" | "image/pjpeg" => "image/jpeg",
        "audio/x-wav" | "audio/wave" => "audio/wav",
        "audio/mp3" => "audio/mpeg",
        "application/x-zip-compressed" | "application/x-zip" => "application/zip",
        "application/x-rar-compressed" => "application/vnd.rar",
        "application/x-gzip" => "application/gzip",
        "application/javascript" | "application/x-javascript" => "text/javascript",
        "text/xml" => "application/xml",
        "application/x-msdownload" | "application/x-msdos-program" => {
            "application/vnd.microsoft.portable-executable"
        }
        other => other,
    };
    KINDS.iter().find(|k| k.mime == mime).map(|k| k.ext)
}

/// The kind for a MIME type, when the name says nothing.
pub fn by_mime(mime: &str) -> Option<&'static Kind> {
    let ext = ext_for_mime(mime)?;
    KINDS.iter().find(|k| k.ext == ext)
}

/// `text/html; charset=utf-8` -> `text/html`.
pub fn essence(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// The last extension of a file name, lowercase, without the dot.
pub fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() || ext.len() > 16 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// Opening this file can run code, judged by its name (which is what decides what the
/// operating system does with it).
pub fn is_risky(name: &str) -> bool {
    by_name(name).is_some_and(|k| k.risky)
}

/// What the first bytes of a file say it is, when the name says nothing. Returns a kind
/// from the table.
pub fn sniff(head: &[u8]) -> Option<&'static Kind> {
    let ext = if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if head.starts_with(b"\xff\xd8\xff") {
        "jpg"
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        "gif"
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        "webp"
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        "wav"
    } else if head.starts_with(b"%PDF-") {
        "pdf"
    } else if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        "zip"
    } else if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        "7z"
    } else if head.starts_with(b"Rar!\x1a\x07") {
        "rar"
    } else if head.starts_with(b"\x1f\x8b") {
        "gz"
    } else if head.starts_with(b"MZ") {
        "exe"
    } else if head.starts_with(b"\x7fELF") {
        "elf"
    } else if head.starts_with(b"\x1aE\xdf\xa3") {
        "mkv"
    } else if head.starts_with(b"OggS") {
        "ogg"
    } else if head.starts_with(b"fLaC") {
        "flac"
    } else if head.starts_with(b"ID3") {
        "mp3"
    } else if head.len() >= 12 && &head[4..8] == b"ftyp" {
        match &head[8..12] {
            b"avif" | b"avis" => "avif",
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc" => "heic",
            b"qt  " => "mov",
            b"M4A " => "m4a",
            _ => "mp4",
        }
    } else if head.starts_with(b"{\\rtf") {
        "rtf"
    } else if head.starts_with(b"SQLite format 3\0") {
        "sqlite"
    } else {
        return None;
    };
    KINDS.iter().find(|k| k.ext == ext)
}

/// The file looks like a program, whatever its name (Windows, Linux or macOS).
pub fn looks_like_program(head: &[u8]) -> bool {
    head.starts_with(b"MZ")
        || head.starts_with(b"\x7fELF")
        || head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_unique_and_lowercase() {
        for (i, a) in KINDS.iter().enumerate() {
            assert_eq!(a.ext, a.ext.to_ascii_lowercase());
            assert!(
                KINDS[i + 1..].iter().all(|b| b.ext != a.ext),
                "{} is listed twice",
                a.ext
            );
        }
    }

    #[test]
    fn names_and_mimes() {
        assert_eq!(by_name("Report.PDF").unwrap().mime, "application/pdf");
        assert_eq!(by_name("photo.heic").unwrap().look, Look::Media);
        assert!(by_name("README").is_none());
        assert!(by_name(".bashrc").is_none());
        assert_eq!(ext_for_mime("image/jpeg; charset=binary"), Some("jpg"));
        assert_eq!(ext_for_mime("application/x-zip-compressed"), Some("zip"));
        assert_eq!(ext_for_mime("application/octet-stream"), None);
        assert_eq!(ext_for_mime("application/x-msdownload"), Some("exe"));
    }

    #[test]
    fn risky_files() {
        for name in [
            "setup.exe",
            "a.MSI",
            "run.bat",
            "x.ps1",
            "y.js",
            "z.iso",
            "m.docm",
        ] {
            assert!(is_risky(name), "{name}");
        }
        for name in [
            "a.png", "b.zip", "c.pdf", "d.docx", "e.mkv", "f.txt", "noext",
        ] {
            assert!(!is_risky(name), "{name}");
        }
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff(b"%PDF-1.7\n").unwrap().ext, "pdf");
        assert_eq!(sniff(b"\0\0\0\x18ftypheic\0\0").unwrap().ext, "heic");
        assert_eq!(sniff(b"PK\x03\x04....").unwrap().ext, "zip");
        assert!(sniff(b"hello").is_none());
        assert!(looks_like_program(b"MZ\x90\0"));
    }
}
