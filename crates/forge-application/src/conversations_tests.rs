    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-conv-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn conversation_persists_messages_and_attachment_text_across_reopen() {
        let dir = temp_dir("persist");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service
            .create_conversation(None, Some("Requirements"), ConversationMode::Agent)
            .unwrap();
        let note_path = dir.join("requirements.md");
        std::fs::write(&note_path, "Must support offline mode.").unwrap();
        let attachment = service.import_attachment(&note_path, None).unwrap();
        service
            .send_message(
                conversation.id.as_str(),
                SenderKind::User,
                None,
                "Please implement this.",
                &[attachment.id.clone()],
                None,
            )
            .unwrap();
        service
            .append_message(
                conversation.id.as_str(),
                SenderKind::Agent,
                Some("builtin:general"),
                vec![ContentPart::Text { text: "On it.".into() }],
                None,
                "complete",
            )
            .unwrap();

        let context = service.context_text(conversation.id.as_str(), 4000).unwrap();
        assert!(context.contains("User: Please implement this."));
        assert!(context.contains("offline mode"));
        assert!(context.contains("Agent(builtin:general): On it."));

        drop(service);
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let reopened = ConversationService::new(storage, &dir);
        let loaded = reopened.get_conversation(conversation.id.as_str()).unwrap();
        assert_eq!(loaded.last_message_seq, 2);
        let history = reopened.history(conversation.id.as_str(), 10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].attachments.len(), 1);
        assert_eq!(reopened.attachment_bytes(&history[0].attachments[0]).unwrap(), b"Must support offline mode.");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn context_text_keeps_tail_and_marks_truncation() {
        let dir = temp_dir("ctx");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service
            .create_conversation(None, Some("Long"), ConversationMode::Chat)
            .unwrap();
        for i in 0..10 {
            service
                .append_message(
                    conversation.id.as_str(),
                    SenderKind::User,
                    None,
                    vec![ContentPart::Text { text: format!("message-{i} {}", "x".repeat(60)) }],
                    None,
                    "complete",
                )
                .unwrap();
        }
        let context = service.context_text(conversation.id.as_str(), 200).unwrap();
        assert!(context.starts_with("... (earlier conversation omitted)"));
        assert!(context.contains("message-9"));
        assert!(context.chars().count() <= 200);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recent_images_are_returned_newest_first() {
        let dir = temp_dir("images");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = ConversationService::new(storage, &dir);
        let conversation = service.create_conversation(None, None, ConversationMode::Agent).unwrap();
        let img = service
            .import_attachment_bytes("a.png", &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some("image/png"))
            .unwrap();
        service
            .send_message(conversation.id.as_str(), SenderKind::User, None, "look", &[img.id.clone()], None)
            .unwrap();
        let images = service.recent_image_attachments(conversation.id.as_str(), 4).unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].display_name, "a.png");
        // once an agent has replied, the old image belongs to history and is not re-sent
        service
            .append_message(
                conversation.id.as_str(),
                SenderKind::Agent,
                Some("assistant"),
                vec![ContentPart::Text { text: "seen it".into() }],
                None,
                "complete",
            )
            .unwrap();
        assert!(service.recent_image_attachments(conversation.id.as_str(), 4).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
