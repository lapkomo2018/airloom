use std::{env, fs, path::PathBuf};
fn main() -> std::io::Result<()> {
    let dir = PathBuf::from(env::var_os("OUT_DIR").expect("output directory"));
    for file in ["index.html", "player.js", "dsp.js", "style.css"] {
        println!("cargo:rerun-if-changed=web/{file}");
    }
    let page = fs::read_to_string("web/index.html")?
        .replace("/* style */", &fs::read_to_string("web/style.css")?)
        .replace("/* dsp */", &fs::read_to_string("web/dsp.js")?)
        .replace("/* player */", &fs::read_to_string("web/player.js")?);
    fs::write(dir.join("receiver.html"), page)?;
    let mut rgba = Vec::new();
    for y in 0i32..64 {
        for x in 0i32..64 {
            let corner = |n: i32| ((n - 32).abs() - 18).max(0);
            let mut pixel = if corner(x).pow(2) + corner(y).pow(2) > 196 {
                [0u8; 4]
            } else {
                [21, 25, 52, 255]
            };
            for (offset, height) in [(0, 7), (9, 16), (18, 22), (27, 12), (36, 6)] {
                let dx = x - 14 - offset;
                let dy = (y - 32).clamp(-height, height);
                let distance = (dx as f32 + dy as f32 * 0.21).powi(2) + (y - 32 - dy).pow(2) as f32;
                if distance <= 12.25 {
                    pixel = if offset == 27 {
                        [164, 155, 255, 255]
                    } else {
                        [205, 250, 117, 255]
                    };
                }
            }
            rgba.extend(pixel);
        }
    }
    fs::write(dir.join("icon.rgba"), &rgba)?;
    let mut ico = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    for n in [
        40u32 + 16384 + 512,
        22,
        40,
        64,
        128,
        0x200001,
        0,
        16384,
        0,
        0,
        0,
        0,
    ] {
        ico.extend(n.to_le_bytes());
    }
    for row in rgba.as_chunks::<256>().0.iter().rev() {
        for p in row.as_chunks::<4>().0 {
            ico.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    ico.resize(ico.len() + 512, 0);
    let file = dir.join("airloom.ico");
    fs::write(&file, ico)?;
    winresource::WindowsResource::new()
        .set_icon(file.to_str().expect("icon path"))
        .set("ProductName", "Airloom")
        .set("FileDescription", "Airloom · Desktop audio sender")
        .compile()
}
