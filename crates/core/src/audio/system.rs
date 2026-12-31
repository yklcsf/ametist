//! Windows' own decoders (Media Foundation).

use std::path::Path;

use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFMediaType, IMFSourceReader, MF_E_INVALIDSTREAMNUMBER, MF_MT_AUDIO_NUM_CHANNELS,
            MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFAudioFormat_Float,
            MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFSTARTUP_LITE, MFStartup,
        },
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    },
    core::{HSTRING, Result},
};

use super::{AudioError, Sink};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

pub fn decode(path: &Path, sink: &mut Sink) -> std::result::Result<(), AudioError> {
    // SAFETY: plain COM calls; every object is owned by this thread.
    unsafe {
        // Both may already have happened on this thread, which is fine.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE).map_err(|_| AudioError::Unsupported)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).map_err(|_| AudioError::Unsupported)?;
        select_audio(&reader).map_err(|e| {
            if e.code() == MF_E_INVALIDSTREAMNUMBER { AudioError::Silent } else { AudioError::Unsupported }
        })?;
        let before = sink.samples.len();
        // A damaged end must not cost the rest of the recording.
        if read(&reader, sink).is_err() && sink.samples.len() == before {
            return Err(AudioError::Unsupported);
        }
    }
    Ok(())
}

unsafe fn select_audio(reader: &IMFSourceReader) -> Result<()> {
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(AUDIO, true)?;
        let wanted: IMFMediaType = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(AUDIO, None, &wanted)
    }
}

unsafe fn read(reader: &IMFSourceReader, sink: &mut Sink) -> Result<()> {
    loop {
        let (mut flags, mut sample) = (0, None);
        unsafe { reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))? };
        if let Some(sample) = sample {
            // Asked for every time, because it can change in the middle of a stream.
            let format = unsafe { reader.GetCurrentMediaType(AUDIO)? };
            let channels = unsafe { format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? };
            let rate = unsafe { format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? };
            let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            unsafe { buffer.Lock(&mut data, None, Some(&mut length))? };
            // SAFETY: the buffer stays locked while the slice is used, and Windows aligns it for floats.
            let samples = unsafe { std::slice::from_raw_parts(data.cast::<f32>(), length as usize / size_of::<f32>()) };
            sink.push(samples, channels as usize, rate);
            unsafe { buffer.Unlock()? };
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(());
        }
    }
}
