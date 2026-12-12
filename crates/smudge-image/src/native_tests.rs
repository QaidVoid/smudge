//! File-worker coverage against isolated test files.

#[cfg(feature = "png")]
mod revisions {
    use std::fs::{self, File};
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use smudge_core::image::Image;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    use crate::load_image;
    use crate::tests::{TestImageFile, in_app, wait_for_images, wake_when_done};

    const FIRST: [u8; 4] = [8, 71, 129, 255];
    const SECOND: [u8; 4] = [129, 71, 8, 255];

    fn bytes(pixel: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::NoCompression);
        let mut writer = encoder.write_header().expect("start a PNG fixture");
        writer
            .write_image_data(&pixel)
            .expect("write one PNG pixel");
        writer.finish().expect("finish the PNG fixture");
        bytes
    }

    fn read(harness: &mut Harness, done: &Receiver<()>, path: &Path) -> Image {
        let source = in_app(harness, || load_image(path));
        wait_for_images(harness, done, std::slice::from_ref(&source));
        source.image().expect("the file worker decoded the image")
    }

    fn same_size_and_time(which: impl FnOnce(&Path, &[u8])) {
        let before = bytes(FIRST);
        let after = bytes(SECOND);
        assert_eq!(before.len(), after.len(), "only the PNG pixels differ");
        let file = TestImageFile::new(&before);
        let original = fs::metadata(&file.0).expect("read the path metadata");
        let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
        let done = wake_when_done(&mut harness);
        let first = read(&mut harness, &done, &file.0);
        assert_eq!(first.pixels(), FIRST.as_slice());
        which(&file.0, &after);
        let current = fs::metadata(&file.0).expect("read the path metadata");
        assert_eq!(current.len(), original.len());
        assert_eq!(
            current.modified().expect("read the current mtime"),
            original.modified().expect("read the original mtime")
        );
        let second = read(&mut harness, &done, &file.0);
        assert_eq!(
            second.pixels(),
            SECOND.as_slice(),
            "same size and mtime must not return old pixels"
        );
        assert_ne!(first.id(), second.id());
    }

    /// Some filesystems sample the clock at a tick boundary. Keep the
    /// mtime fixed and make sure this fixture actually moves the ctime.
    fn rewrite_preserving_mtime(path: &Path, bytes: &[u8]) {
        let before = fs::metadata(path).expect("read metadata before the rewrite");
        let modified = before.modified().expect("the test file has an mtime");
        let stamp = (before.ctime(), before.ctime_nsec());
        for _ in 0..40 {
            let mut file = File::create(path).expect("open the test file for rewriting");
            file.write_all(bytes).expect("replace the PNG pixels");
            file.set_modified(modified)
                .expect("restore the original mtime");
            let after = file.metadata().expect("read the rewritten handle metadata");
            if (after.ctime(), after.ctime_nsec()) != stamp {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the fixture filesystem does not expose an advancing change time");
    }

    #[test]
    fn a_file_changed_after_open_does_not_produce_a_reusable_read() {
        let file = TestImageFile::new(&bytes(FIRST));
        let (handle, metadata) =
            super::super::open_checked(&file.0).expect("open the original regular image");
        let initial = super::super::revision(&metadata);
        let after = bytes(SECOND);
        rewrite_preserving_mtime(&file.0, &after);
        let (input, reusable) = super::super::read_file(handle, &metadata, initial, 1024)
            .expect("read through the original handle");
        assert_eq!(input, after);
        assert!(
            !reusable,
            "revalidate the open handle after copying its bytes"
        );
    }

    #[test]
    fn same_size_and_mtime_rewrite_reloads_the_pixels() {
        same_size_and_time(rewrite_preserving_mtime);
    }

    #[test]
    fn same_size_and_mtime_rename_reloads_the_pixels() {
        same_size_and_time(|path, after| {
            let replacement = TestImageFile::new(after);
            replacement.rename_to(path);
        });
    }
}

#[cfg(target_os = "linux")]
#[test]
fn opening_a_local_fifo_returns_unreadable_without_a_writer() {
    use std::fs;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use rustix::fs::{CWD, Mode, mkfifoat};

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the current clock is after the epoch")
        .as_nanos();
    let parent =
        std::env::temp_dir().join(format!("smudge-image-fifo-{}-{nonce}", std::process::id()));
    fs::create_dir(&parent).expect("create an isolated FIFO fixture directory");
    let path = parent.join("load.png");
    mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).expect("make a local FIFO");
    let (send, result) = mpsc::channel();
    let worker_path = path.clone();
    let worker = thread::spawn(move || {
        let result = super::open_checked(&worker_path);
        let _ = send.send(matches!(result, Err(crate::ImageError::Unreadable)));
    });
    let completed = result.recv_timeout(Duration::from_secs(2));
    fs::remove_file(&path).expect("remove the FIFO fixture");
    fs::remove_dir(&parent).expect("remove the fixture directory");
    assert_eq!(
        completed,
        Ok(true),
        "the checked open does not wait for a FIFO writer"
    );
    worker.join().expect("the FIFO test worker exits");
}
