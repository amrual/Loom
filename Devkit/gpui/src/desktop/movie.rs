mod join;
mod tag;

use super::still::{LoomMovieFormat, upright};
use loom_win32_shell::hello::ensure_apartment;
use safer_ffi::prelude::*;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
};
use windows::{
    Foundation::{IClosable, PropertyValue, TimeSpan, TypedEventHandler},
    Media::{
        Core::{
            AudioStreamDescriptor, MediaStreamSample, MediaStreamSource, MediaStreamSourceErrorStatus,
            MediaStreamSourceSampleRequest, MediaStreamSourceSampleRequestDeferral,
            MediaStreamSourceSampleRequestedEventArgs, MediaStreamSourceStartingEventArgs, VideoStreamDescriptor,
        },
        MediaProperties::{
            AudioEncodingProperties, MediaEncodingProfile, MediaEncodingSubtypes, MediaPropertySet,
            VideoEncodingProperties, VideoEncodingQuality,
        },
        Transcoding::{MediaTranscoder, PrepareTranscodeResult},
    },
    Storage::{
        FileAccessMode, StorageOpenOptions,
        Streams::{DataWriter, FileOpenDisposition, FileRandomAccessStream, IRandomAccessStream},
    },
    Win32::{
        Foundation::{E_ABORT, E_FAIL},
        Media::MediaFoundation::{
            CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize, MF_MT_TRANSFER_FUNCTION,
            MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MFNominalRange_0_255,
            MFNominalRange_16_235, MFVideoPrimaries_BT709, MFVideoPrimaries_SMPTE170M, MFVideoTransFunc_709, MFVideoTransferMatrix_BT601,
            MFVideoTransferMatrix_BT709,
        },
    },
    core::{HSTRING, Interface, Ref, Result},
};

const WRITTEN: u32 = 0;
const SKIPPED: u32 = 1;
const FAILED: u32 = 2;
const SECOND: i64 = 10_000_000;
const RATE: u32 = 30;
const LARGEST_QUEUE: usize = 128 << 20;
const SOUND_RATE: u32 = 48_000;
const SOUND_BITS: u32 = 96_000;

struct Waiting {
    request: MediaStreamSourceSampleRequest,
    deferral: MediaStreamSourceSampleRequestDeferral,
}

struct Answer(Waiting, Option<MediaStreamSample>);

#[derive(Default)]
struct Track {
    samples: VecDeque<MediaStreamSample>,
    waiting: Option<Waiting>,
}

type Finished = extern "C" fn(u32, bool);

struct Movie {
    format: LoomMovieFormat,
    source: Option<MediaStreamSource>,
    newest: Option<(Vec<u8>, i64)>,
    heard: i64,
    pictures: Track,
    sounds: Track,
    is_over: bool,
    is_cancelled: bool,
    is_written: Option<bool>,
    finished: Option<(u32, Finished)>,
}

#[derive(Default)]
struct Movies {
    last: u32,
    open: HashMap<u32, Movie>,
}

static MOVIES: LazyLock<Mutex<Movies>> = LazyLock::new(Mutex::default);

fn movies() -> MutexGuard<'static, Movies> {
    MOVIES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_open<T>(id: u32, work: impl FnOnce(&mut Movie) -> T) -> Option<T> {
    movies()
        .open
        .get_mut(&id)
        .filter(|movie| !movie.is_over && !movie.is_cancelled)
        .map(work)
}

impl LoomMovieFormat {
    fn shown(self) -> (u32, u32) {
        if self.turn.is_multiple_of(2) { (self.width, self.height) } else { (self.height, self.width) }
    }

    fn bit_rate(self) -> u32 {
        if self.bit_rate > 0 {
            return self.bit_rate.clamp(100_000, 50_000_000);
        }
        (self.width * self.height / 20 * 3).saturating_mul(RATE).clamp(500_000, 12_000_000)
    }

    fn colors(self) -> [u32; 4] {
        let (primaries, matrix) = if self.bt601 {
            (MFVideoPrimaries_SMPTE170M, MFVideoTransferMatrix_BT601)
        } else {
            (MFVideoPrimaries_BT709, MFVideoTransferMatrix_BT709)
        };
        let range = if self.full_range { MFNominalRange_0_255 } else { MFNominalRange_16_235 };
        [primaries.0, MFVideoTransFunc_709.0, matrix.0, range.0].map(i32::cast_unsigned)
    }

    fn color(self, properties: &MediaPropertySet) -> Result<()> {
        let keys = [MF_MT_VIDEO_PRIMARIES, MF_MT_TRANSFER_FUNCTION, MF_MT_YUV_MATRIX, MF_MT_VIDEO_NOMINAL_RANGE];
        for (key, value) in keys.into_iter().zip(self.colors()) {
            properties.Insert(key, &PropertyValue::CreateUInt32(value)?)?;
        }
        Ok(())
    }

    fn video(self) -> Result<VideoEncodingProperties> {
        let (width, height) = self.shown();
        let video = VideoEncodingProperties::CreateUncompressed(&MediaEncodingSubtypes::Nv12()?, width, height)?;
        video.FrameRate()?.SetNumerator(RATE)?;
        video.FrameRate()?.SetDenominator(1)?;
        self.color(&video.Properties()?)?;
        Ok(video)
    }

    fn profile(self) -> Result<MediaEncodingProfile> {
        let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD720p)?;
        let sound = (self.sound_rate > 0).then(|| AudioEncodingProperties::CreateAac(SOUND_RATE, 1, SOUND_BITS));
        profile.SetAudio(sound.transpose()?.as_ref())?;
        let video = profile.Video()?;
        let (width, height) = self.shown();
        video.SetWidth(width)?;
        video.SetHeight(height)?;
        video.SetBitrate(self.bit_rate())?;
        video.FrameRate()?.SetNumerator(RATE)?;
        video.FrameRate()?.SetDenominator(1)?;
        let properties = video.Properties()?;
        self.color(&properties)?;
        for (key, value) in [(CODECAPI_AVEncMPVGOPSize, 2 * RATE), (CODECAPI_AVEncMPVDefaultBPictureCount, 0)] {
            properties.Insert(key, &PropertyValue::CreateUInt32(value)?)?;
        }
        Ok(profile)
    }
}

impl Answer {
    fn send(self) -> Result<()> {
        let Self(waiting, sample) = self;
        let sent = sample.map_or(Ok(()), |sample| waiting.request.SetSample(&sample));
        sent.and(waiting.deferral.Complete())
    }
}

impl Track {
    fn answer(&mut self, is_over: bool) -> Option<Answer> {
        if self.samples.is_empty() && !is_over {
            return None;
        }
        self.waiting.take().map(|waiting| Answer(waiting, self.samples.pop_front()))
    }
}

fn stream_source(id: u32, format: LoomMovieFormat) -> Result<MediaStreamSource> {
    let pictures = VideoStreamDescriptor::Create(&format.video()?)?;
    let source = if format.sound_rate > 0 {
        let sound = AudioStreamDescriptor::Create(&AudioEncodingProperties::CreatePcm(format.sound_rate, 1, 16)?)?;
        MediaStreamSource::CreateFromDescriptors(&pictures, &sound)?
    } else {
        MediaStreamSource::CreateFromDescriptor(&pictures)?
    };
    source.SetBufferTime(TimeSpan::default())?;
    source.Starting(&TypedEventHandler::new(|_, event: Ref<MediaStreamSourceStartingEventArgs>| {
        event.ok()?.Request()?.SetActualStartPosition(TimeSpan::default())
    }))?;
    source.SampleRequested(&TypedEventHandler::new(move |_, event: Ref<MediaStreamSourceSampleRequestedEventArgs>| {
        let request = event.ok()?.Request()?;
        let is_sound = request.StreamDescriptor()?.cast::<AudioStreamDescriptor>().is_ok();
        let waiting = Waiting { deferral: request.GetDeferral()?, request };
        let answer = match movies().open.get_mut(&id) {
            Some(movie) if !movie.is_cancelled => {
                let track = if is_sound { &mut movie.sounds } else { &mut movie.pictures };
                track.waiting = Some(waiting);
                track.answer(movie.is_over)
            }
            _ => Some(Answer(waiting, None)),
        };
        answer.map_or(Ok(()), Answer::send)
    }))?;
    Ok(source)
}

fn prepare(id: u32, stream: &IRandomAccessStream, format: LoomMovieFormat, hardware: bool) -> Result<PrepareTranscodeResult> {
    let source = stream_source(id, format)?;
    match movies().open.get_mut(&id) {
        Some(movie) if !movie.is_cancelled => movie.source = Some(source.clone()),
        _ => return Err(E_ABORT.into()),
    }
    let transcoder = MediaTranscoder::new()?;
    transcoder.SetHardwareAccelerationEnabled(hardware)?;
    let prepared = transcoder.PrepareMediaStreamSourceTranscodeAsync(&source, stream, &format.profile()?)?.join()?;
    if prepared.CanTranscode()? { Ok(prepared) } else { Err(E_FAIL.into()) }
}

fn record(id: u32, stream: &IRandomAccessStream, format: LoomMovieFormat) -> Result<()> {
    prepare(id, stream, format, true).or_else(|_| prepare(id, stream, format, false))?.TranscodeAsync()?.join()?;
    if movies().open.get(&id).is_none_or(|movie| movie.is_cancelled) { Err(E_ABORT.into()) } else { Ok(()) }
}

fn name(path: &str) -> HSTRING {
    HSTRING::from(path.replace('/', "\\"))
}

fn to_new_file(path: &str, fill: impl FnOnce(&IRandomAccessStream) -> Result<[u32; 4]>) -> Result<()> {
    ensure_apartment();
    let stream = FileRandomAccessStream::OpenWithOptionsAsync(
        &name(path),
        FileAccessMode::ReadWrite,
        StorageOpenOptions::None,
        FileOpenDisposition::CreateNew,
    )?
    .join()?;
    let result = fill(&stream);
    let closed = stream.cast::<IClosable>().and_then(|stream| stream.Close());
    match result.and_then(|colors| closed.map(|()| colors)) {
        Ok(colors) => {
            let _ = tag::tell_colors(path, colors);
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(path);
            Err(error)
        }
    }
}

fn place(ticks: i64, timescale: i32) -> Option<i64> {
    let time = (i128::from(ticks) * i128::from(SECOND)).checked_div(i128::from(timescale))?;
    i64::try_from(time).ok()
}

fn sample(bytes: &[u8], time: i64, duration: i64) -> Result<MediaStreamSample> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    let sample = MediaStreamSample::CreateFromBuffer(&writer.DetachBuffer()?, TimeSpan { Duration: time })?;
    sample.SetDuration(TimeSpan { Duration: duration })?;
    Ok(sample)
}

fn nv12(planes: &[u8], format: LoomMovieFormat) -> Vec<u8> {
    let (width, height) = (format.width as usize, format.height as usize);
    let (luma, chroma) = planes.split_at(width * height);
    let (blue, red) = chroma.split_at(chroma.len() / 2);
    let pairs: Vec<[u8; 2]> = blue.iter().zip(red).map(|(blue, red)| [*blue, *red]).collect();
    let mut picture = upright(luma.as_chunks::<1>().0, width, format.turn);
    picture.extend(upright(&pairs, width / 2, format.turn));
    picture
}

fn add_picture(id: u32, (picture, start): (Vec<u8>, i64), end: i64) -> bool {
    let Ok(sample) = sample(&picture, start, end - start) else { return false };
    let answer = with_open(id, |movie| {
        movie.pictures.samples.push_back(sample);
        movie.pictures.answer(false)
    });
    answer.is_some_and(|answer| answer.is_none_or(|answer| answer.send().is_ok()))
}

fn result(done: bool) -> u32 {
    if done { WRITTEN } else { FAILED }
}

fn end(id: u32, is_written: bool) {
    let mut movies = movies();
    let Some(movie) = movies.open.get_mut(&id) else { return };
    (movie.source, movie.newest) = (None, None);
    (movie.pictures, movie.sounds) = Default::default();
    (movie.is_over, movie.is_written) = (true, Some(is_written));
    let finished = movie.finished.take();
    if movie.is_cancelled {
        movies.open.remove(&id);
    }
    drop(movies);
    if let Some((reply, finished)) = finished {
        finished(reply, is_written);
    }
}

#[ffi_export]
pub fn loom_movie_start(path: char_p::Ref<'_>, format: LoomMovieFormat) -> u32 {
    if !format.is_valid() {
        return 0;
    }
    let movie = Movie {
        format,
        source: None,
        newest: None,
        heard: 0,
        pictures: Track::default(),
        sounds: Track::default(),
        is_over: false,
        is_cancelled: false,
        is_written: None,
        finished: None,
    };
    let id = {
        let mut movies = movies();
        movies.last = movies.last.checked_add(1).unwrap_or(1);
        let id = movies.last;
        movies.open.insert(id, movie);
        id
    };
    let path = path.to_string();
    let started = thread::Builder::new()
        .name("loom-movie".into())
        .spawn(move || {
            let result = to_new_file(&path, |stream| record(id, stream, format).map(|()| format.colors()));
            end(id, result.is_ok());
        })
        .is_ok();
    if started {
        return id;
    }
    movies().open.remove(&id);
    0
}

#[ffi_export]
pub fn loom_movie_frame(id: u32, planes: c_slice::Ref<'_, u8>, ticks: i64, timescale: i32) -> u32 {
    let Some((format, last, queue)) = with_open(id, |movie| {
        (movie.format, movie.newest.as_ref().map_or(-1, |(_, time)| *time), movie.pictures.samples.len())
    }) else {
        return FAILED;
    };
    let Some(time) = place(ticks, timescale) else { return FAILED };
    if planes.len() != format.byte_count() || time <= last {
        return FAILED;
    }
    if (queue + 2) * planes.len() > LARGEST_QUEUE {
        return SKIPPED;
    }
    let picture = nv12(&planes, format);
    match with_open(id, |movie| movie.newest.replace((picture, time))) {
        Some(Some(previous)) => result(add_picture(id, previous, time)),
        Some(None) => WRITTEN,
        None => FAILED,
    }
}

#[ffi_export]
pub fn loom_movie_sound(id: u32, bytes: c_slice::Ref<'_, u8>) -> u32 {
    let count = bytes.len() as i64 / 2;
    let Some(Some((start, end))) = with_open(id, |movie| {
        let rate = i64::from(movie.format.sound_rate);
        (rate > 0 && count > 0).then(|| {
            let start = movie.heard;
            movie.heard += count;
            (start * SECOND / rate, movie.heard * SECOND / rate)
        })
    }) else {
        return FAILED;
    };
    let Ok(sample) = sample(&bytes[..count as usize * 2], start, end - start) else { return FAILED };
    let answer = with_open(id, |movie| {
        movie.sounds.samples.push_back(sample);
        movie.sounds.answer(false)
    });
    result(answer.is_some_and(|answer| answer.is_none_or(|answer| answer.send().is_ok())))
}

#[ffi_export]
pub fn loom_movie_finish(id: u32, ticks: i64, timescale: i32, reply: u32, finished: extern "C" fn(u32, bool)) {
    match place(ticks, timescale) {
        Some(end) => {
            if let Some(newest) = with_open(id, |movie| movie.newest.take()).flatten() {
                let end = end.max(newest.1 + 1);
                add_picture(id, newest, end);
            }
        }
        None => loom_movie_cancel(id),
    }
    let mut movies = movies();
    let answers = match movies.open.get_mut(&id) {
        Some(movie) if movie.is_written.is_none() && movie.finished.is_none() => {
            movie.is_over = true;
            movie.finished = Some((reply, finished));
            [movie.pictures.answer(true), movie.sounds.answer(true)]
        }
        movie => {
            let is_written = movie.is_some_and(|movie| movie.is_written == Some(true));
            drop(movies);
            return finished(reply, is_written);
        }
    };
    drop(movies);
    for answer in answers.into_iter().flatten() {
        let _ = answer.send();
    }
}

#[ffi_export]
pub fn loom_movie_cancel(id: u32) {
    let mut movies = movies();
    if movies.open.get(&id).is_some_and(|movie| movie.is_written.is_some()) {
        movies.open.remove(&id);
    }
    let Some(movie) = movies.open.get_mut(&id) else { return };
    movie.is_cancelled = true;
    let (source, waiting) = (movie.source.take(), [movie.pictures.waiting.take(), movie.sounds.waiting.take()]);
    drop(movies);
    if let Some(source) = source {
        let _ = source.NotifyError(MediaStreamSourceErrorStatus::Other);
    }
    for waiting in waiting.into_iter().flatten() {
        let _ = waiting.deferral.Complete();
    }
}

#[cfg(test)]
mod tests;
