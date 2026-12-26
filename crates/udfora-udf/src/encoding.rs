use encoding_rs::Encoding;

use crate::error::{Result, UdfError};

#[derive(Debug, Clone)]
pub struct DecodedXml {
    pub text: String,
    pub encoding_name: String,
    pub had_replacement_chars: bool,
}

/// Decodes raw XML bytes honoring UTF-8 BOM and XML `encoding="..."` declarations
/// (including legacy UYAP `windows-1254` / `ISO-8859-9` archives).
pub fn decode_xml_bytes(raw: &[u8]) -> Result<DecodedXml> {
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = std::str::from_utf8(&raw[3..])
            .map_err(|e| UdfError::Encoding(format!("invalid UTF-8 after BOM: {e}")))?;
        return Ok(DecodedXml {
            text: s.to_string(),
            encoding_name: "UTF-8".to_string(),
            had_replacement_chars: false,
        });
    }

    let declared = detect_declared_encoding(raw);
    if let Some(label) = declared {
        if label.eq_ignore_ascii_case("utf-8") || label.eq_ignore_ascii_case("utf8") {
            let s = std::str::from_utf8(raw)
                .map_err(|e| UdfError::Encoding(format!("invalid UTF-8 XML bytes: {e}")))?;
            return Ok(DecodedXml {
                text: s.to_string(),
                encoding_name: "UTF-8".to_string(),
                had_replacement_chars: false,
            });
        }

        let enc = Encoding::for_label(label.as_bytes()).ok_or_else(|| {
            UdfError::Encoding(format!("unsupported XML character encoding '{label}'"))
        })?;
        let (decoded, _, had_errors) = enc.decode(raw);
        return Ok(DecodedXml {
            text: decoded.into_owned(),
            encoding_name: enc.name().to_string(),
            had_replacement_chars: had_errors,
        });
    }

    // Default to strict UTF-8 per XML 1.0 specification.
    if let Ok(s) = std::str::from_utf8(raw) {
        return Ok(DecodedXml {
            text: s.to_string(),
            encoding_name: "UTF-8".to_string(),
            had_replacement_chars: false,
        });
    }

    Err(UdfError::Encoding(
        "XML bytes are not valid UTF-8 and no supported legacy encoding declaration was present"
            .to_string(),
    ))
}

fn detect_declared_encoding(raw: &[u8]) -> Option<String> {
    let header_len = raw.len().min(256);
    let header = String::from_utf8_lossy(&raw[..header_len]);
    let decl_start = header.find("<?xml")?;
    let decl_end = header[decl_start..].find("?>")? + decl_start;
    let decl = &header[decl_start..decl_end];

    let enc_idx = decl.find("encoding=")?;
    let rest = decl[enc_idx + "encoding=".len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let after_quote = &rest[1..];
    let end_quote = after_quote.find(quote)?;
    Some(after_quote[..end_quote].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_windows_1254_turkish_xml() {
        let xml_utf8 =
            "<?xml version=\"1.0\" encoding=\"windows-1254\"?><template>İSTANBUL çğıöşü</template>";
        let (encoded, _, _) = encoding_rs::WINDOWS_1254.encode(xml_utf8);
        let decoded = decode_xml_bytes(&encoded).unwrap();
        assert_eq!(decoded.encoding_name, "windows-1254");
        assert!(!decoded.had_replacement_chars);
        assert!(decoded.text.contains("İSTANBUL çğıöşü"));
    }
}
