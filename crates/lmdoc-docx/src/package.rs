use crate::DocxError;
use crate::document::EmittedDocument;
use crate::styles::{escape_attr, escape_text};
use lmdoc_theme::ThemeSpec;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const ROOT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

const NUMBERING_XML_PREFIX: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="0">
    <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="◦"/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="▪"/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="3"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="–"/><w:lvlJc w:val="left"/></w:lvl>
  </w:abstractNum>
  <w:abstractNum w:abstractNumId="1">
    <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%2)"/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%3)"/><w:lvlJc w:val="left"/></w:lvl>
    <w:lvl w:ilvl="3"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlText w:val="%4."/><w:lvlJc w:val="left"/></w:lvl>
  </w:abstractNum>
  <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
  <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>"#;

fn build_numbering_xml(ordered_lists: &[(u32, u32)]) -> String {
    let mut xml = String::from(NUMBERING_XML_PREFIX);
    for &(num_id, start) in ordered_lists {
        let safe_start = start.max(1);
        xml.push_str(&format!(
            "\n  <w:num w:numId=\"{num_id}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"{safe_start}\"/></w:lvlOverride></w:num>"
        ));
    }
    xml.push_str("\n</w:numbering>");
    xml
}

const SETTINGS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:updateFields w:val="true"/>
</w:settings>"#;

pub fn build_standalone(
    emitted: &EmittedDocument,
    styles_xml: &str,
    theme: &ThemeSpec,
) -> Result<Vec<u8>, DocxError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let content_types = build_content_types(emitted);
        let doc_rels = build_document_rels(emitted);

        write_part(&mut zip, opts, "[Content_Types].xml", content_types.as_bytes())?;
        write_part(&mut zip, opts, "_rels/.rels", ROOT_RELS_XML.as_bytes())?;
        write_part(&mut zip, opts, "word/_rels/document.xml.rels", doc_rels.as_bytes())?;
        write_part(&mut zip, opts, "word/styles.xml", styles_xml.as_bytes())?;
        let numbering_xml = build_numbering_xml(&emitted.ordered_lists);
        write_part(&mut zip, opts, "word/numbering.xml", numbering_xml.as_bytes())?;
        write_part(&mut zip, opts, "word/settings.xml", SETTINGS_XML.as_bytes())?;
        write_part(&mut zip, opts, "word/document.xml", emitted.document_xml.as_bytes())?;

        if !emitted.footnotes.is_empty() {
            let fn_xml = build_footnotes_xml(&emitted.footnotes, theme);
            write_part(&mut zip, opts, "word/footnotes.xml", fn_xml.as_bytes())?;
        }
        if emitted.has_header {
            let hdr_xml = build_header_xml(&theme.header_footer.header_text, theme);
            write_part(&mut zip, opts, "word/header1.xml", hdr_xml.as_bytes())?;
        }
        if emitted.has_footer {
            let ftr_xml = build_footer_xml(theme);
            write_part(&mut zip, opts, "word/footer1.xml", ftr_xml.as_bytes())?;
        }
        for media in &emitted.media {
            write_part(&mut zip, opts, &format!("word/{}", media.target), &media.bytes)?;
        }

        zip.finish()?;
    }
    Ok(cursor.into_inner())
}

/// Reuses a user-provided `reference.docx` master template, replacing `word/document.xml`
/// and safely merging dynamic media parts and hyperlink/image relationships.
pub fn build_from_reference(
    reference_path: &Path,
    emitted: &EmittedDocument,
) -> Result<Vec<u8>, DocxError> {
    let raw = std::fs::read(reference_path)?;
    let mut src = ZipArchive::new(Cursor::new(raw))?;
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut dst = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        for idx in 0..src.len() {
            let mut file = src.by_index(idx)?;
            let name = file.name().to_string();
            if name == "word/document.xml" {
                continue;
            }
            let mut buf = Vec::new();
            file.read_to_end(&mut buf)?;

            if name == "word/_rels/document.xml.rels" {
                let merged = merge_document_rels(String::from_utf8_lossy(&buf).as_ref(), emitted);
                write_part(&mut dst, opts, &name, merged.as_bytes())?;
            } else if name == "[Content_Types].xml" {
                let merged = merge_content_types(String::from_utf8_lossy(&buf).as_ref());
                write_part(&mut dst, opts, &name, merged.as_bytes())?;
            } else {
                write_part(&mut dst, opts, &name, &buf)?;
            }
        }

        for media in &emitted.media {
            write_part(&mut dst, opts, &format!("word/{}", media.target), &media.bytes)?;
        }
        write_part(&mut dst, opts, "word/document.xml", emitted.document_xml.as_bytes())?;
        dst.finish()?;
    }
    Ok(cursor.into_inner())
}

fn merge_document_rels(existing: &str, emitted: &EmittedDocument) -> String {
    let mut additions = String::new();
    for (rid, url) in &emitted.hyperlinks {
        if !existing.contains(&format!("Id=\"{rid}\"")) {
            additions.push_str(&format!(
                "\n  <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                escape_attr(rid),
                escape_attr(url),
            ));
        }
    }
    for media in &emitted.media {
        if !existing.contains(&format!("Id=\"{}\"", media.rel_id)) {
            additions.push_str(&format!(
                "\n  <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{}\"/>",
                escape_attr(&media.rel_id),
                escape_attr(&media.target),
            ));
        }
    }
    if additions.is_empty() {
        return existing.to_string();
    }
    if let Some(pos) = existing.rfind("</Relationships>") {
        let mut out = String::with_capacity(existing.len() + additions.len());
        out.push_str(&existing[..pos]);
        out.push_str(&additions);
        out.push('\n');
        out.push_str(&existing[pos..]);
        out
    } else {
        existing.to_string()
    }
}

fn merge_content_types(existing: &str) -> String {
    let mut additions = String::new();
    for (ext, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
    ] {
        if !existing.contains(&format!("Extension=\"{ext}\"")) {
            additions.push_str(&format!(
                "\n  <Default Extension=\"{ext}\" ContentType=\"{mime}\"/>"
            ));
        }
    }
    if additions.is_empty() {
        return existing.to_string();
    }
    if let Some(pos) = existing.rfind("</Types>") {
        let mut out = String::with_capacity(existing.len() + additions.len());
        out.push_str(&existing[..pos]);
        out.push_str(&additions);
        out.push('\n');
        out.push_str(&existing[pos..]);
        out
    } else {
        existing.to_string()
    }
}

fn build_content_types(emitted: &EmittedDocument) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
  <Default Extension="gif" ContentType="image/gif"/>
  <Default Extension="webp" ContentType="image/webp"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
  <Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#,
    );
    if !emitted.footnotes.is_empty() {
        xml.push_str(
            "\n  <Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>",
        );
    }
    if emitted.has_header {
        xml.push_str(
            "\n  <Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>",
        );
    }
    if emitted.has_footer {
        xml.push_str(
            "\n  <Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
        );
    }
    xml.push_str("\n</Types>");
    xml
}

fn build_document_rels(emitted: &EmittedDocument) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
    );
    if !emitted.footnotes.is_empty() {
        xml.push_str(
            "\n  <Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>",
        );
    }
    if emitted.has_header {
        xml.push_str(
            "\n  <Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>",
        );
    }
    if emitted.has_footer {
        xml.push_str(
            "\n  <Relationship Id=\"rId6\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>",
        );
    }
    for (rid, url) in &emitted.hyperlinks {
        xml.push_str(&format!(
            "\n  <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
            escape_attr(rid),
            escape_attr(url),
        ));
    }
    for media in &emitted.media {
        xml.push_str(&format!(
            "\n  <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{}\"/>",
            escape_attr(&media.rel_id),
            escape_attr(&media.target),
        ));
    }
    xml.push_str("\n</Relationships>");
    xml
}

fn build_footnotes_xml(footnotes: &[(u32, String)], theme: &ThemeSpec) -> String {
    let lat = escape_attr(&theme.fonts.body_latin);
    let cjk = escape_attr(&theme.fonts.body_cjk);
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
  <w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#,
    );
    for (id, text) in footnotes {
        xml.push_str(&format!(
            r#"
  <w:footnote w:id="{id}"><w:p><w:pPr><w:ind w:firstLine="0" w:firstLineChars="0"/></w:pPr><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r><w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve"> {text}</w:t></w:r></w:p></w:footnote>"#,
            text = escape_text(text),
        ));
    }
    xml.push_str("\n</w:footnotes>");
    xml
}

fn build_header_xml(header_text: &str, theme: &ThemeSpec) -> String {
    let lat = escape_attr(&theme.fonts.body_latin);
    let cjk = escape_attr(&theme.fonts.body_cjk);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="4" w:space="4" w:color="CBD5E1"/></w:pBdr><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:color w:val="64748B"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t>{text}</w:t></w:r></w:p>
</w:hdr>"#,
        text = escape_text(header_text),
    )
}

fn build_footer_xml(theme: &ThemeSpec) -> String {
    let lat = escape_attr(&theme.fonts.body_latin);
    let cjk = escape_attr(&theme.fonts.body_cjk);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:pPr><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:color w:val="64748B"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve">— </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:color w:val="64748B"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve"> / </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:color w:val="64748B"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve"> —</w:t></w:r></w:p>
</w:ftr>"#
    )
}

fn write_part<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    opts: SimpleFileOptions,
    path: &str,
    bytes: &[u8],
) -> Result<(), DocxError> {
    zip.start_file(path, opts)?;
    zip.write_all(bytes)?;
    Ok(())
}
