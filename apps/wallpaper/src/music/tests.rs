use super::*;

fn header(tag: u32, bits: u16, channels: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: tag as u16,
        nChannels: channels,
        nSamplesPerSec: 48_000,
        nBlockAlign: channels * (bits / 8),
        wBitsPerSample: bits,
        ..Default::default()
    }
}

#[test]
fn mix_formats_reject_unsupported_or_inconsistent_layouts() {
    let mut mix = header(WAVE_FORMAT_EXTENSIBLE, 32, 8);
    assert!(Format::parse(mix, None).is_err());
    let float = Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
    let pcm = Some(KSDATAFORMAT_SUBTYPE_PCM);
    assert_eq!(Format::parse(mix, float).unwrap().sample, Sample::Float);
    assert_eq!(Format::parse(mix, pcm).unwrap().sample, Sample::I32);
    mix.nBlockAlign = 31;
    assert!(Format::parse(mix, float).is_err());
    assert!(Format::parse(header(WAVE_FORMAT_PCM, 16, 0), None).is_err());
    assert!(Format::parse(header(WAVE_FORMAT_IEEE_FLOAT, 24, 2), None).is_err());
}

#[test]
fn a_tone_on_the_last_channel_survives_each_decoder() {
    for (tag, bits) in [
        (WAVE_FORMAT_PCM, 8),
        (WAVE_FORMAT_PCM, 16),
        (WAVE_FORMAT_PCM, 24),
        (WAVE_FORMAT_PCM, 32),
        (WAVE_FORMAT_IEEE_FLOAT, 32),
        (WAVE_FORMAT_IEEE_FLOAT, 64),
    ] {
        let format = Format::parse(header(tag, bits, 8), None).unwrap();
        let mut a = Analyser::default();
        for block in 0..25 {
            let mut packet = Vec::new();
            for i in 0..480 {
                let phase = (block * 480 + i) as f32 * std::f32::consts::TAU * 60. / 48000.;
                for channel in 0..8 {
                    let v = if channel == 7 { phase.sin() * 0.5 } else { 0. };
                    match format.sample {
                        Sample::U8 => packet.push((128. + v * 128.) as u8),
                        Sample::Float => packet.extend(v.to_le_bytes()),
                        Sample::Double => packet.extend(f64::from(v).to_le_bytes()),
                        _ => {
                            let integer = (v * i32::MAX as f32) as i32;
                            packet.extend_from_slice(&integer.to_le_bytes()[4 - usize::from(bits / 8)..]);
                        }
                    }
                }
            }
            format.feed(&packet, &mut a);
            let levels = a.advance(0.01, 0.5);
            if block == 24 {
                assert!(levels.bass > 0.75 && levels.mid < 0.2 && levels.treble < 0.1, "{format:?}: {levels:?}");
            }
        }
    }
}
