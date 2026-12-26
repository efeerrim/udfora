//! CSS and legacy HTML colour values.

use udfora_document::Color;

/// Parses a CSS colour. Translucent colours are blended with white paper; fully transparent and
/// unknown values return `None`.
pub(super) fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        return parse_hex(hex);
    }
    if let Some(open) = value.find('(') {
        let arguments = value[open + 1..].strip_suffix(')')?;
        return parse_function(value[..open].trim(), arguments);
    }
    named_color(&value)
}

/// Parses a colour attribute such as `bgcolor`, where the `#` is often missing.
pub(super) fn parse_legacy_color(value: &str) -> Option<Color> {
    let bare = value.trim();
    parse_color(bare).or_else(|| (bare.len() == 6).then(|| parse_hex(bare)).flatten())
}

fn parse_hex(hex: &str) -> Option<Color> {
    let digits: Vec<u8> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let wide = |i: usize| digits[i] * 17;
    let pair = |i: usize| digits[i] * 16 + digits[i + 1];
    match digits.len() {
        3 => Some(Color::rgb(wide(0), wide(1), wide(2))),
        4 => blend([wide(0), wide(1), wide(2)], f64::from(wide(3)) / 255.0),
        6 => Some(Color::rgb(pair(0), pair(2), pair(4))),
        8 => blend([pair(0), pair(2), pair(4)], f64::from(pair(6)) / 255.0),
        _ => None,
    }
}

fn parse_function(name: &str, arguments: &str) -> Option<Color> {
    let parts: Vec<&str> = arguments
        .split([',', '/', ' ', '\t', '\n'])
        .filter(|p| !p.is_empty())
        .collect();
    let number = |i: usize, percent_of: f64| -> Option<f64> {
        let text = parts.get(i)?;
        let value = match text.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok()? / 100.0 * percent_of,
            None => text.trim_end_matches("deg").parse::<f64>().ok()?,
        };
        value.is_finite().then_some(value)
    };
    let alpha = if parts.len() > 3 {
        number(3, 1.0)?
    } else {
        1.0
    };
    let rgb = match name {
        "rgb" | "rgba" => {
            let channel = |i| Some(number(i, 255.0)?.round().clamp(0.0, 255.0) as u8);
            [channel(0)?, channel(1)?, channel(2)?]
        }
        "hsl" | "hsla" => {
            let hue = number(0, 360.0)?.rem_euclid(360.0) / 30.0;
            let saturation = (number(1, 1.0)?).clamp(0.0, 1.0);
            let lightness = (number(2, 1.0)?).clamp(0.0, 1.0);
            let spread = saturation * lightness.min(1.0 - lightness);
            let channel = |offset: f64| {
                let k = (offset + hue) % 12.0;
                let v = lightness - spread * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
                (v * 255.0).round() as u8
            };
            [channel(0.0), channel(8.0), channel(4.0)]
        }
        _ => return None,
    };
    blend(rgb, alpha)
}

fn blend(rgb: [u8; 3], alpha: f64) -> Option<Color> {
    if alpha <= 0.0 {
        return None;
    }
    let alpha = alpha.min(1.0);
    let mix = |c: u8| (f64::from(c) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
    Some(Color::rgb(mix(rgb[0]), mix(rgb[1]), mix(rgb[2])))
}

fn named_color(name: &str) -> Option<Color> {
    let hex = NAMED
        .split_ascii_whitespace()
        .find_map(|item| item.strip_prefix(name)?.strip_prefix('='))?;
    parse_hex(hex)
}

/// CSS named colours plus the two system colours Word writes.
const NAMED: &str = "
aliceblue=f0f8ff antiquewhite=faebd7 aqua=00ffff aquamarine=7fffd4 azure=f0ffff beige=f5f5dc
bisque=ffe4c4 black=000000 blanchedalmond=ffebcd blue=0000ff blueviolet=8a2be2 brown=a52a2a
burlywood=deb887 cadetblue=5f9ea0 chartreuse=7fff00 chocolate=d2691e coral=ff7f50
cornflowerblue=6495ed cornsilk=fff8dc crimson=dc143c cyan=00ffff darkblue=00008b
darkcyan=008b8b darkgoldenrod=b8860b darkgray=a9a9a9 darkgreen=006400 darkgrey=a9a9a9
darkkhaki=bdb76b darkmagenta=8b008b darkolivegreen=556b2f darkorange=ff8c00 darkorchid=9932cc
darkred=8b0000 darksalmon=e9967a darkseagreen=8fbc8f darkslateblue=483d8b darkslategray=2f4f4f
darkslategrey=2f4f4f darkturquoise=00ced1 darkviolet=9400d3 deeppink=ff1493 deepskyblue=00bfff
dimgray=696969 dimgrey=696969 dodgerblue=1e90ff firebrick=b22222 floralwhite=fffaf0
forestgreen=228b22 fuchsia=ff00ff gainsboro=dcdcdc ghostwhite=f8f8ff gold=ffd700
goldenrod=daa520 gray=808080 green=008000 greenyellow=adff2f grey=808080 honeydew=f0fff0
hotpink=ff69b4 indianred=cd5c5c indigo=4b0082 ivory=fffff0 khaki=f0e68c lavender=e6e6fa
lavenderblush=fff0f5 lawngreen=7cfc00 lemonchiffon=fffacd lightblue=add8e6 lightcoral=f08080
lightcyan=e0ffff lightgoldenrodyellow=fafad2 lightgray=d3d3d3 lightgreen=90ee90
lightgrey=d3d3d3 lightpink=ffb6c1 lightsalmon=ffa07a lightseagreen=20b2aa lightskyblue=87cefa
lightslategray=778899 lightslategrey=778899 lightsteelblue=b0c4de lightyellow=ffffe0
lime=00ff00 limegreen=32cd32 linen=faf0e6 magenta=ff00ff maroon=800000 mediumaquamarine=66cdaa
mediumblue=0000cd mediumorchid=ba55d3 mediumpurple=9370db mediumseagreen=3cb371
mediumslateblue=7b68ee mediumspringgreen=00fa9a mediumturquoise=48d1cc mediumvioletred=c71585
midnightblue=191970 mintcream=f5fffa mistyrose=ffe4e1 moccasin=ffe4b5 navajowhite=ffdead
navy=000080 oldlace=fdf5e6 olive=808000 olivedrab=6b8e23 orange=ffa500 orangered=ff4500
orchid=da70d6 palegoldenrod=eee8aa palegreen=98fb98 paleturquoise=afeeee palevioletred=db7093
papayawhip=ffefd5 peachpuff=ffdab9 peru=cd853f pink=ffc0cb plum=dda0dd powderblue=b0e0e6
purple=800080 rebeccapurple=663399 red=ff0000 rosybrown=bc8f8f royalblue=4169e1
saddlebrown=8b4513 salmon=fa8072 sandybrown=f4a460 seagreen=2e8b57 seashell=fff5ee
sienna=a0522d silver=c0c0c0 skyblue=87ceeb slateblue=6a5acd slategray=708090 slategrey=708090
snow=fffafa springgreen=00ff7f steelblue=4682b4 tan=d2b48c teal=008080 thistle=d8bfd8
tomato=ff6347 turquoise=40e0d0 violet=ee82ee wheat=f5deb3 white=ffffff whitesmoke=f5f5f5
yellow=ffff00 yellowgreen=9acd32 windowtext=000000 window=ffffff
";
