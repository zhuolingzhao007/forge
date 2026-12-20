    use super::*;
    use forge_store::Storage;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-attachments-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn base64_encode_matches_reference_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"abc"), "YWJj");
        assert_eq!(base64_encode("こんにちは".as_bytes()), "44GT44KT44Gr44Gh44Gv");
    }

    #[test]
    fn parses_png_dimensions_from_header() {
        let mut png = vec![0u8; 33];
        png[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&800u32.to_be_bytes());
        png[20..24].copy_from_slice(&600u32.to_be_bytes());
        assert_eq!(image_dimensions(&png, "image/png"), Some((800, 600)));
    }

    #[test]
    fn imports_text_and_image_files_with_representations() {
        let dir = temp_dir("import");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = AttachmentService::new(storage.clone(), &dir);

        let text_path = dir.join("notes.md");
        std::fs::write(&text_path, "# Title\nbody text").unwrap();
        let text = service.import_file(&text_path, None).unwrap();
        assert_eq!(text.status, AttachmentStatus::Ready);
        assert!(text.text_preview().unwrap().contains("body text"));
        assert_eq!(text.display_name, "notes.md");

        let png_path = dir.join("screen.png");
        let mut png = vec![0u8; 33];
        png[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&402u32.to_be_bytes());
        png[20..24].copy_from_slice(&874u32.to_be_bytes());
        std::fs::write(&png_path, &png).unwrap();
        let image = service.import_file(&png_path, None).unwrap();
        assert_eq!(image.status, AttachmentStatus::Ready);
        assert_eq!(image.image_dimensions(), Some((402, 874)));
        assert!(describe_attachment(&image).contains("402x874"));
        assert_eq!(service.read_bytes(&image).unwrap(), png);

        // same content imported again shares the content-addressed artifact
        let png_copy = dir.join("screen-copy.png");
        std::fs::write(&png_copy, &png).unwrap();
        let image2 = service.import_file(&png_copy, None).unwrap();
        assert_ne!(image.id, image2.id);
        assert_eq!(image.artifact_id, image2.artifact_id);

        // reopen from disk: attachment metadata and bytes persist
        drop(service);
        let reopened = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service2 = AttachmentService::new(reopened, &dir);
        let loaded = service2.storage().get_attachment(image.id.as_str()).unwrap().unwrap();
        assert_eq!(service2.read_bytes(&loaded).unwrap(), png);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_binary_keeps_original_in_cas() {
        let dir = temp_dir("binary");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = AttachmentService::new(storage, &dir);
        let attachment = service
            .import_bytes("archive.bin", &[0, 1, 2, 3], Some("application/octet-stream"))
            .unwrap();
        assert_eq!(attachment.status, AttachmentStatus::Unsupported);
        assert_eq!(service.read_bytes(&attachment).unwrap(), vec![0, 1, 2, 3]);
        assert!(describe_attachment(&attachment).contains("archive.bin"));
        let _ = std::fs::remove_dir_all(dir);
    }
