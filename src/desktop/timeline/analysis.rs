use lewton::inside_ogg::OggStreamReader;
use std::io::Cursor;

pub(super) const WINDOWS_PER_SECOND: f64 = 120.;

#[derive(Debug)]
pub(super) struct Analysis {
    pub peaks: Vec<f32>,
    pub beats: Vec<f64>,
    pub duration: f64,
}

pub(super) fn analyze(bytes: &[u8]) -> Result<Analysis, &'static str> {
    let mut reader =
        OggStreamReader::new(Cursor::new(bytes)).map_err(|_| "Invalid Ogg Vorbis file")?;
    let rate = reader.ident_hdr.audio_sample_rate;
    let channels = usize::from(reader.ident_hdr.audio_channels);
    if rate == 0 || channels == 0 {
        return Err("Invalid audio format");
    }
    let mut peaks = Vec::new();
    let mut novelty = Vec::new();
    let mut bass = vec![0_f32; channels];
    // Isolate kick energy and track attacks against a slower rolling baseline.
    let low_pass = 1. - (-std::f32::consts::TAU * 130. / rate as f32).exp();
    let mut peak = 0_f32;
    let mut energy = 0_f32;
    let mut bass_energy = 0_f32;
    let mut slow_bass = 0_f32;
    let mut slow_energy = 0_f32;
    let mut count = 0;
    let mut frames = 0_u64;
    let mut window = 0;
    loop {
        let packet = reader
            .read_dec_packet_itl()
            .map_err(|_| "Damaged Ogg Vorbis stream")?;
        if reader.ident_hdr.audio_sample_rate != rate
            || usize::from(reader.ident_hdr.audio_channels) != channels
        {
            return Err("The song changes sample format");
        }
        let Some(samples) = packet else { break };
        for frame in samples.chunks_exact(channels) {
            for (sample, low) in frame.iter().zip(&mut bass) {
                let sample = *sample as f32 / 32768.;
                *low += low_pass * (sample - *low);
                peak = peak.max(sample.abs());
                energy += sample * sample;
                bass_energy += *low * *low;
            }
            count += channels;
            frames += 1;
            let index = (frames as f64 * WINDOWS_PER_SECOND / f64::from(rate)) as usize;
            if index != window {
                let rms = (energy / count as f32).sqrt();
                let kick = (bass_energy / count as f32).sqrt();
                let attack =
                    (kick - slow_bass * 1.28).max(0.) + 0.35 * (rms - slow_energy * 1.32).max(0.);
                novelty.push(attack);
                peaks.push(peak);
                slow_bass += 0.09 * (kick - slow_bass);
                slow_energy += 0.09 * (rms - slow_energy);
                peak = 0.;
                energy = 0.;
                bass_energy = 0.;
                window = index;
                count = 0;
            }
        }
    }
    if count > 0 {
        peaks.push(peak);
    }
    if peaks.is_empty() {
        return Err("The song has no samples");
    }
    let ceiling = peaks.iter().copied().fold(0.06, f32::max);
    for peak in &mut peaks {
        *peak = (*peak / ceiling).sqrt();
    }
    let duration = frames as f64 / f64::from(rate);
    Ok(Analysis {
        peaks,
        beats: strongest_hits(&novelty),
        duration,
    })
}

fn strongest_hits(novelty: &[f32]) -> Vec<f64> {
    let max = novelty.iter().copied().fold(0., f32::max);
    let threshold = (0.18 * max).max(0.018);
    let mut hits: Vec<usize> = Vec::new();
    for (index, window) in novelty.windows(3).enumerate() {
        let [left, peak, right] = [window[0], window[1], window[2]];
        if peak < threshold || peak < left || peak <= right {
            continue;
        }
        let at = index + 1;
        if let Some(last) = hits.last_mut()
            && at - *last < 16
        {
            if peak > novelty[*last] {
                *last = at;
            }
        } else {
            hits.push(at);
        }
    }
    hits.into_iter()
        .map(|index| (index as f64 + 0.5) / WINDOWS_PER_SECOND)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clustered_peaks_choose_the_strongest_attack() {
        let mut novelty = [0.; 100];
        novelty[9] = 0.08;
        novelty[15] = 0.45;
        novelty[60] = 0.26;
        novelty[80] = 0.01;
        assert_eq!(strongest_hits(&novelty), vec![15.5 / 120., 60.5 / 120.]);
        assert!(strongest_hits(&[0.; 60]).is_empty());
    }
}
