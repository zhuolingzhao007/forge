use crate::ids::{
    ArtifactId, AttachmentId, ChangeSetId, ConversationId, DiagnosticId, MessageId, ProjectId, RunId,
    TaskId, TeamInstanceId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationMode {
    Chat,
    Agent,
    Team,
    Mission,
}

impl ConversationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Agent => "agent",
            Self::Team => "team",
            Self::Mission => "mission",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "chat" => Self::Chat,
            "agent" => Self::Agent,
            "team" => Self::Team,
            "mission" => Self::Mission,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ConversationParticipant {
    pub participant_id: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Conversation {
    pub id: ConversationId,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    pub title: String,
    pub mode: ConversationMode,
    #[serde(default)]
    pub participants: Vec<ConversationParticipant>,
    #[serde(default)]
    pub active_team: Option<TeamInstanceId>,
    #[serde(default)]
    pub active_runs: Vec<RunId>,
    pub revision: u64,
    #[serde(default)]
    pub last_message_seq: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderKind {
    User,
    Agent,
    System,
    Team,
}

impl SenderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::System => "system",
            Self::Team => "team",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "user" => Self::User,
            "agent" => Self::Agent,
            "system" => Self::System,
            "team" => Self::Team,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    Image {
        attachment_id: AttachmentId,
    },
    File {
        attachment_id: AttachmentId,
    },
    WorkspaceFile {
        project_id: ProjectId,
        path: String,
        #[serde(default)]
        revision: Option<String>,
    },
    CodeSelection {
        path: String,
        start_line: u32,
        end_line: u32,
    },
    Screenshot {
        artifact_id: ArtifactId,
    },
    Diff {
        change_set_id: ChangeSetId,
    },
    Diagnostic {
        diagnostic_id: DiagnosticId,
    },
    TaskReference {
        task_id: TaskId,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub id: MessageId,
    pub conversation_id: ConversationId,
    pub sequence: u64,
    pub sender_kind: SenderKind,
    #[serde(default)]
    pub sender_id: Option<String>,
    pub parts: Vec<ContentPart>,
    #[serde(default)]
    pub reply_to: Option<MessageId>,
    #[serde(default = "complete_status")]
    pub status: String,
    pub created_at: i64,
}

fn complete_status() -> String {
    "complete".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentStatus {
    Uploading,
    Stored,
    Processing,
    Ready,
    Unsupported,
    Failed,
}

impl AttachmentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Uploading => "uploading",
            Self::Stored => "stored",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Unsupported => "unsupported",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "uploading" => Self::Uploading,
            "stored" => Self::Stored,
            "processing" => Self::Processing,
            "ready" => Self::Ready,
            "unsupported" => Self::Unsupported,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachmentRepresentation {
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub artifact_id: Option<ArtifactId>,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Attachment {
    pub id: AttachmentId,
    pub artifact_id: ArtifactId,
    pub display_name: String,
    pub media_type: String,
    pub size_bytes: u64,
    pub status: AttachmentStatus,
    #[serde(default)]
    pub representations: Vec<AttachmentRepresentation>,
    #[serde(default)]
    pub metadata: Value,
    pub created_at: i64,
}

impl Attachment {
    /// Best available text representation (for context assembly).
    pub fn text_preview(&self) -> Option<&str> {
        self.representations
            .iter()
            .find_map(|r| r.text.as_deref().filter(|t| !t.is_empty()))
    }

    pub fn is_image(&self) -> bool {
        self.media_type.starts_with("image/")
    }

    pub fn image_dimensions(&self) -> Option<(u32, u32)> {
        self.representations.iter().find_map(|r| {
            let w = r.metadata.get("width").and_then(|v| v.as_u64())? as u32;
            let h = r.metadata.get("height").and_then(|v| v.as_u64())? as u32;
            Some((w, h))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageWithAttachments {
    pub message: Message,
    pub attachments: Vec<Attachment>,
}
