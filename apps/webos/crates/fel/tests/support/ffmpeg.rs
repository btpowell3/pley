//! FFmpeg as the judge: it decodes streams given to it through a pipe.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

/// Runs FFmpeg on a stream and gives what it writes to `each`, in pieces of `size` bytes.
pub fn run(stream: Vec<u8>, arguments: &[&str], size: usize, each: impl FnMut(usize, &[u8])) {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-f", "hevc", "-i", "-", "-fps_mode", "passthrough"]).args(arguments).arg("-");
    pipe(command, stream, size, each);
}

/// Runs FFprobe on a stream and gives each frame it tells about.
pub fn probe(stream: Vec<u8>, arguments: &[&str], each: impl FnMut(&str)) {
    let mut command = Command::new("ffprobe");
    command.args(["-v", "error", "-f", "hevc"]).args(arguments).arg("-");
    let mut text = Vec::new();
    pipe(command, stream, 1 << 16, |_, piece| text.extend(piece));
    // Lines end as Windows has them, there.
    String::from_utf8(text).unwrap().replace('\r', "").split("[/FRAME]").for_each(each);
}

fn pipe(mut command: Command, stream: Vec<u8>, size: usize, mut each: impl FnMut(usize, &[u8])) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("FFmpeg isn't there");
    let mut input = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || drop(input.write_all(&stream)));
    let mut errors = child.stderr.take().unwrap();
    let complaints = std::thread::spawn(move || {
        let mut text = String::new();
        drop(errors.read_to_string(&mut text));
        text
    });
    let mut output = child.stdout.take().unwrap();
    let mut piece = vec![0; size];
    let mut index = 0;
    loop {
        let mut filled = 0;
        while filled < size {
            match output.read(&mut piece[filled..]).unwrap() {
                0 => break,
                count => filled += count,
            }
        }
        if filled == 0 {
            break;
        }
        each(index, &piece[..filled]);
        index += 1;
    }
    writer.join().unwrap();
    child.wait().unwrap();
    let complaints = complaints.join().unwrap();
    assert!(complaints.is_empty(), "FFmpeg: {}", &complaints[..complaints.len().min(2000)]);
}

/// The checksum of every frame, in the order FFmpeg gives them.
pub fn checksums(stream: Vec<u8>) -> Vec<String> {
    let mut text = Vec::new();
    run(stream, &["-pix_fmt", "yuv420p10le", "-f", "framemd5"], 1 << 16, |_, piece| text.extend(piece));
    let text = String::from_utf8(text).unwrap();
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines.map(|line| line.rsplit(',').next().unwrap().trim().to_owned()).collect()
}
