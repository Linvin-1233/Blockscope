//! With diagnostics, set BLOCKSCOPE_SAMPLE_ORACLE to a new file and
//! BLOCKSCOPE_RECORD to capture the original walk. Repeat without
//! BLOCKSCOPE_RECORD to check every pre-downsample channel and depth bit.
use super::{Mutex, StreamTile};
use std::io::{Read, Write};

pub(super) fn compare(tiles: &mut [Mutex<StreamTile>]) {
    let Some(path) = std::env::var_os("BLOCKSCOPE_SAMPLE_ORACLE") else {
        return;
    };
    let write = std::env::var_os("BLOCKSCOPE_RECORD").is_some();
    let mut file = if write {
        std::fs::File::create_new(path).expect("sample oracle needs a new reference path")
    } else {
        std::fs::File::open(path).unwrap()
    };
    let mut raw = Vec::new();
    let mut reference = Vec::new();
    for tile in tiles {
        let t = tile.get_mut().unwrap();
        raw.clear();
        for i in 0..t.job.width as usize * t.job.height as usize {
            for c in t.colors.get(i).copied().unwrap_or([0.; 4]) {
                raw.extend_from_slice(&c.to_bits().to_le_bytes());
            }
            raw.extend_from_slice(
                &t.depths
                    .get(i)
                    .unwrap_or(&f64::INFINITY)
                    .to_bits()
                    .to_le_bytes(),
            );
        }
        if write {
            file.write_all(&raw).unwrap();
        } else {
            reference.resize(raw.len(), 0);
            file.read_exact(&mut reference).unwrap();
            if let Some(i) = raw.iter().zip(&reference).position(|(a, b)| a != b) {
                let n = i / 24;
                let x = t.job.x0 + n as u32 % t.job.width;
                let y = t.job.y0 + n as u32 / t.job.width;
                assert_eq!(raw[i], reference[i], "sample ({x},{y}) byte {}", i % 24);
            }
        }
    }
    if !write {
        assert_eq!(file.read(&mut [0]).unwrap(), 0);
    }
}
