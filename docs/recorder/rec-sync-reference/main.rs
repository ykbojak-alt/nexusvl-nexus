// A/V-sync PoC: WGC frames + cpal loopback + cpal mic, one shared epoch (Instant).
// Each audio chunk carries the Instant it was captured at; after capture we rebuild an
// audio lane exactly as long as the video wallclock (pad leading silence, trim tail).
// Video is retimed (setpts) to the same wallclock so picture and sound share one timeline.
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAPTURE_SECS: u64 = 20;
const FFMPEG: &str = r"D:\tools\ffmpeg\ffmpeg.exe";
const FFPROBE: &str = r"D:\tools\ffmpeg\ffprobe.exe";

// One captured audio chunk: samples (interleaved f32) + the Instant its first sample covers.
struct Chunk { t_start: Instant, samples: Vec<f32> }

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let epoch = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));

    // Shared video timeline markers (set from the WGC thread).
    let video_start: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let video_end: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

    // Audio: chunks with timestamps.
    let loop_chunks: Arc<Mutex<Vec<Chunk>>> = Arc::new(Mutex::new(Vec::new()));
    let mic_chunks: Arc<Mutex<Vec<Chunk>>> = Arc::new(Mutex::new(Vec::new()));
    let loop_info = Arc::new(Mutex::new((0u32, 0u16)));
    let mic_info = Arc::new(Mutex::new((0u32, 0u16)));

    let _loop_stream = start_capture("loop", loop_chunks.clone(), loop_info.clone(), epoch)?;
    let _mic_stream = start_capture("mic", mic_chunks.clone(), mic_info.clone(), epoch)?;
    println!("audio: loop={:?} mic={:?}", *loop_info.lock().unwrap(), *mic_info.lock().unwrap());

    let (mw, mh) = primary_monitor_size()?;
    println!("primary monitor: {mw}x{mh}");

    let video_path = r"D:\Temp\rec-spike\raw.mp4";
    let mut ff = Command::new(FFMPEG)
        .args(["-hide_banner","-loglevel","error","-y",
               "-f","rawvideo","-pix_fmt","bgra","-s",&format!("{mw}x{mh}"),"-r","30","-i","-",
               "-c:v","libx264","-preset","veryfast","-crf","23","-pix_fmt","yuv420p", video_path])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut ff_stdin = ff.stdin.take().unwrap();

    let (stop2, frames2, vs2, ve2) = (stop.clone(), frames.clone(), video_start.clone(), video_end.clone());
    let vthread = std::thread::spawn(move || {
        let push: Box<dyn FnMut(&[u8]) + Send> = Box::new(move |buf: &[u8]| { let _ = ff_stdin.write_all(buf); });
        if let Err(e) = capture_video(stop2, frames2, vs2, ve2, push) { eprintln!("video thread: {e}"); }
    });

    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(CAPTURE_SECS) {
        std::thread::sleep(Duration::from_millis(1000));
        println!("t={:.1}s frames={} loop_chunks={} mic_chunks={}",
            t0.elapsed().as_secs_f64(), frames.load(Ordering::Relaxed),
            loop_chunks.lock().unwrap().len(), mic_chunks.lock().unwrap().len());
    }
    stop.store(true, Ordering::Relaxed);
    let _ = vthread.join();
    let vstatus = ff.wait()?;
    println!("ffmpeg video exit: {:?}", vstatus.code());

    // --- Video wallclock: T = last_frame - first_frame; raw.mp4 length = N/30 ---
    let vs = video_start.lock().unwrap().ok_or("no video_start")?;
    let ve = video_end.lock().unwrap().ok_or("no video_end")?;
    let n = frames.load(Ordering::Relaxed) as f64;
    let t_wall = ve.duration_since(vs).as_secs_f64();
    let raw_len = n / 30.0; // raw.mp4 as ffmpeg wrote it
    println!("video: {} frames, wallclock={:.3}s, raw.mp4_len={:.3}s", n, t_wall, raw_len);

    // --- Build audio lanes as long as the wallclock, placed by chunk timestamps ---
    let loop_wav = r"D:\Temp\rec-spike\loop_sync.wav";
    let mic_wav = r"D:\Temp\rec-spike\mic_sync.wav";
    let (lsr, lch) = *loop_info.lock().unwrap();
    let (msr, mch) = *mic_info.lock().unwrap();
    let loop_lane = build_lane(&loop_chunks.lock().unwrap(), vs, t_wall, lsr, lch);
    let mic_lane = build_lane(&mic_chunks.lock().unwrap(), vs, t_wall, msr, mch);
    if lsr > 0 { write_wav(loop_wav, &loop_lane, lsr, lch)?; }
    if msr > 0 { write_wav(mic_wav, &mic_lane, msr, mch)?; }
    println!("audio lanes: loop_frames={} mic_frames={} (each = {:.3}s)", loop_lane.len()/(lch.max(1) as usize), mic_lane.len()/(mch.max(1) as usize), t_wall);

    // --- Mux: retime video to wallclock (setpts) + audio lanes both = t_wall ---
    let final_mp4 = r"D:\Temp\rec-spike\final_sync.mp4";
    let scale = if raw_len > 0.0 { t_wall / raw_len } else { 1.0 };
    let mut args: Vec<String> = ["-hide_banner","-loglevel","error","-y","-i",video_path].iter().map(|s| s.to_string()).collect();
    if lsr > 0 { args.push("-i".into()); args.push(loop_wav.into()); }
    if msr > 0 { args.push("-i".into()); args.push(mic_wav.into()); }
    // -vf setpts compresses video to the wallclock duration; -fps_mode cfr keeps it simple.
    args.extend(["-filter:v",&format!("setpts=PTS*{scale}"),"-r","30","-map","0:v"].iter().map(|s| s.to_string()));
    if lsr > 0 { args.push("-map".into()); args.push("1:a".into()); }
    if msr > 0 { let idx = if lsr > 0 { 2 } else { 1 }; args.push("-map".into()); args.push(format!("{idx}:a")); }
    args.extend(["-c:v","libx264","-preset","veryfast","-crf","23","-c:a","aac","-shortest",final_mp4].iter().map(|s| s.to_string()));
    let m = Command::new(FFMPEG).args(&args).status()?;
    println!("mux exit: {:?}", m.code());

    // --- Verify with ffprobe: video vs each audio length ---
    println!("=== ffprobe final_sync.mp4:");
    let probe = Command::new(FFPROBE)
        .args(["-hide_banner","-v","error","-show_entries","stream=index,codec_type,duration",
               "-show_entries","format=duration","-of","default=noprint_wrappers=1", final_mp4])
        .output()?;
    print!("{}", String::from_utf8_lossy(&probe.stdout));
    let _ = epoch;
    Ok(())
}

fn build_lane(chunks: &[Chunk], video_start: Instant, t_wall: f64, sr: u32, ch: u16) -> Vec<f32> {
    let ch = ch.max(1) as usize;
    let total_frames = (t_wall * sr as f64).round().max(0.0) as usize;
    let mut out = vec![0f32; total_frames * ch];
    for c in chunks {
        // Offset of this chunk's first sample relative to the first video frame, in frames.
        let off = if c.t_start >= video_start {
            c.t_start.duration_since(video_start).as_secs_f64()
        } else {
            -video_start.duration_since(c.t_start).as_secs_f64()
        };
        let start_frame = (off * sr as f64).round() as i64;
        let chunk_frames = c.samples.len() / ch;
        for i in 0..chunk_frames {
            let dst = start_frame + i as i64;
            if dst >= 0 && (dst as usize) < total_frames {
                let d = dst as usize * ch;
                let s = i * ch;
                out[d..d + ch].copy_from_slice(&c.samples[s..s + ch]);
            }
        }
    }
    out
}

fn start_capture(kind: &str, chunks: Arc<Mutex<Vec<Chunk>>>, info: Arc<Mutex<(u32,u16)>>, epoch: Instant) -> Result<cpal::Stream, Box<dyn std::error::Error>> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = if kind == "loop" { host.default_output_device().ok_or("no output device")? }
                 else { host.default_input_device().ok_or("no input device")? };
    let cfg = if kind == "loop" { device.default_output_config()? } else { device.default_input_config()? };
    let scfg: cpal::StreamConfig = cfg.clone().into();
    let (sr, ch) = (scfg.sample_rate, scfg.channels);
    *info.lock().unwrap() = (sr, ch);
    let buf_dur = move |n_frames: usize| n_frames as f64 / sr as f64;
    let s2 = chunks.clone();
    let kind_name = kind.to_string();
    let ch_usize = ch.max(1) as usize;
    let err = move |e: cpal::StreamError| eprintln!("{kind_name} stream err: {e}");
    // Each chunk's first sample covers (now - chunk_duration) .. now.
    let push = move |samples: Vec<f32>| {
        if samples.is_empty() { return; }
        let frames = samples.len() / ch_usize;
        let t_end = Instant::now();
        let t_start = t_end.checked_sub(Duration::from_secs_f64(buf_dur(frames))).unwrap_or(epoch);
        if let Ok(mut v) = s2.lock() { v.push(Chunk { t_start, samples }); }
    };
    let p_i16 = push.clone();
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => {
            let p = push;
            device.build_input_stream(&scfg, move |d: &[f32], _: &cpal::InputCallbackInfo| p(d.to_vec()), err, None)?
        }
        cpal::SampleFormat::I16 => {
            let p = p_i16;
            device.build_input_stream(&scfg, move |d: &[i16], _: &cpal::InputCallbackInfo| p(d.iter().map(|&x| x as f32/32768.0).collect()), err, None)?
        }
        other => return Err(format!("{kind}: unsupported {other:?}").into()),
    };
    stream.play()?;
    Ok(stream)
}

fn primary_monitor_size() -> Result<(u32,u32), Box<dyn std::error::Error>> {
    use windows_capture::monitor::Monitor;
    let m = Monitor::primary()?;
    Ok((m.width()?, m.height()?))
}

fn capture_video(
    stop: Arc<AtomicBool>, frames: Arc<AtomicU64>,
    video_start: Arc<Mutex<Option<Instant>>>, video_end: Arc<Mutex<Option<Instant>>>,
    push: Box<dyn FnMut(&[u8]) + Send>,
) -> Result<(), Box<dyn std::error::Error>> {
    use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
    use windows_capture::graphics_capture_api::InternalCaptureControl;
    use windows_capture::settings::{ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings};
    use windows_capture::monitor::Monitor;
    use windows_capture::frame::Frame;

    struct H {
        stop: Arc<AtomicBool>, frames: Arc<AtomicU64>,
        video_start: Arc<Mutex<Option<Instant>>>, video_end: Arc<Mutex<Option<Instant>>>,
        push: Box<dyn FnMut(&[u8]) + Send>,
    }
    impl GraphicsCaptureApiHandler for H {
        type Flags = (Arc<AtomicBool>, Arc<AtomicU64>, Arc<Mutex<Option<Instant>>>, Arc<Mutex<Option<Instant>>>, Box<dyn FnMut(&[u8]) + Send>);
        type Error = Box<dyn std::error::Error + Send + Sync>;
        fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
            let (s,f,vs,ve,p) = ctx.flags;
            Ok(H { stop: s, frames: f, video_start: vs, video_end: ve, push: p })
        }
        fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
            let now = Instant::now();
            if self.video_start.lock().unwrap().is_none() { *self.video_start.lock().unwrap() = Some(now); }
            *self.video_end.lock().unwrap() = Some(now);
            if self.stop.load(Ordering::Relaxed) { control.stop(); return Ok(()); }
            let mut buf = Vec::new();
            let fb = frame.buffer()?;
            let raw = fb.as_nopadding_buffer(&mut buf);
            (self.push)(raw);
            self.frames.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn on_closed(&mut self) -> Result<(), Self::Error> { Ok(()) }
    }

    let s = Settings::new(
        Monitor::primary()?,
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        (stop.clone(), frames.clone(), video_start.clone(), video_end.clone(), push),
    );
    H::start(s)?;
    Ok(())
}

fn write_wav(path: &str, samples: &[f32], sr: u32, ch: u16) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    let bits = 16u16; let ba = ch * bits / 8;
    let data_len = (samples.len() * 2) as u32;
    f.write_all(b"RIFF")?; f.write_all(&(36 + data_len).to_le_bytes())?; f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?; f.write_all(&16u32.to_le_bytes())?; f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&ch.to_le_bytes())?; f.write_all(&sr.to_le_bytes())?; f.write_all(&(sr * ba as u32).to_le_bytes())?;
    f.write_all(&ba.to_le_bytes())?; f.write_all(&bits.to_le_bytes())?;
    f.write_all(b"data")?; f.write_all(&data_len.to_le_bytes())?;
    for &s in samples { let v = (s.clamp(-1.0,1.0) * 32767.0) as i16; f.write_all(&v.to_le_bytes())?; }
    Ok(())
}
