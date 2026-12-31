//! Decoders that come with the program.

use std::{fs::File, path::Path, sync::LazyLock};

use symphonia::core::{
    codecs::{audio::AudioDecoderOptions, registry::CodecRegistry},
    errors::Error,
    formats::{TrackType, probe::Hint},
    io::MediaSourceStream,
};
use symphonia_adapter_libopus::OpusDecoder;

use super::{AudioError, Sink};

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder::<OpusDecoder>();
    codecs
});

pub fn decode(path: &Path, sink: &mut Sink) -> Result<(), AudioError> {
    let file = File::open(path).map_err(|_| AudioError::Missing)?;
    let mut hint = Hint::new();
    hint.with_extension(&super::extension(path));
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|_| AudioError::Unsupported)?;

    let track = format.default_track(TrackType::Audio).ok_or(AudioError::Silent)?;
    let id = track.id;
    let parameters = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(AudioError::Unsupported)?;
    let mut decoder =
        CODECS.make_audio_decoder(parameters, &AudioDecoderOptions::default()).map_err(|_| AudioError::Unsupported)?;

    let mut samples = Vec::new();
    // A damaged end must not cost the rest of the recording.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let (channels, rate) = (audio.spec().channels().count(), audio.spec().rate());
                samples.clear();
                audio.copy_to_vec_interleaved(&mut samples);
                sink.push(&samples, channels, rate);
            }
            Err(Error::DecodeError(_) | Error::IoError(_)) => {}
            Err(_) => break,
        }
    }
    Ok(())
}
