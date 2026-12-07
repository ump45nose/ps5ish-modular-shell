//! Decode SSID and security from a Windows WLAN profile without exposing credentials.
pub fn wifi_profile(xml: &str) -> Option<(String, bool)> {
    use quick_xml::{events::Event, Reader};
    let mut reader = Reader::from_str(xml);
    let mut stack = Vec::<String>::new();
    let (mut name, mut hex, mut auth, mut encryption) = (None, None, None, None);
    loop {
        match reader.read_event().ok()? {
            Event::Start(event) => {
                let tag = event.local_name().as_ref().to_owned();
                if stack.len() > 64 {
                    return None;
                }
                let is_ssid = stack.last().is_some_and(|s| s == "SSID");
                let target = (is_ssid && (tag == "name" || tag == "hex"))
                    || tag == "authentication"
                    || tag == "encryption";
                if target {
                    let raw = reader.read_text(event.name()).ok()?;
                    let value = quick_xml::escape::unescape(&raw).ok()?.into_owned();
                    match tag.as_str() {
                        "name" => name = Some(value),
                        "hex" => hex = Some(value),
                        "authentication" => auth = Some(value),
                        "encryption" => encryption = Some(value),
                        _ => {}
                    }
                } else {
                    stack.push(tag);
                }
            }
            Event::End(_) => {
                stack.pop()?;
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return None;
    }
    let ssid = name.filter(|s| !s.is_empty()).or_else(|| {
        hex.and_then(|hex| {
            if hex.len() % 2 != 0 || hex.len() > 64 || !hex.is_ascii() {
                return None;
            }
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            String::from_utf8(bytes).ok()
        })
    })?;
    let secured = auth.is_some_and(|v| !v.eq_ignore_ascii_case("open"))
        || encryption.is_some_and(|v| !v.eq_ignore_ascii_case("none"));
    Some((ssid, secured))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_escaped_and_hex_ssids() {
        assert_eq!(super::wifi_profile("<WLANProfile><SSID><name>A&amp;B</name></SSID><authentication>WPA2PSK</authentication></WLANProfile>"), Some(("A&B".into(), true)));
        assert_eq!(super::wifi_profile("<WLANProfile><SSID><hex>54657374</hex></SSID><authentication>open</authentication><encryption>none</encryption></WLANProfile>"), Some(("Test".into(), false)));
    }
}
