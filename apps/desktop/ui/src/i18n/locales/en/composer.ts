import type { composerZh } from "../zh/composer";

export const composerEn: Record<keyof typeof composerZh, string> = {
  "composer.atMentionHint": "Type @ in the input to reference project files or symbols; autocomplete inserts at the cursor.",
  "composer.attachmentsDisabledRunning": "Cannot add attachments or large text while a task is running",
  "composer.clipboardTextAdded": "Added clipboard text as an attachment ({n} characters)",
  "composer.cycleSuggestionsHint": "Cycle / skill and @ mention suggestions",
  "composer.imageTooLarge": "Clipboard image exceeds 4 MB and cannot be added",
  "composer.maxAttachmentsHint": "You can add up to {n} attachments",
  "composer.noMatchingCommands": "No matching commands or skills",
  "composer.pasteImageOrText": "Paste image or large text",
  "composer.pastedTextAttached": "Added pasted text as an attachment ({n} characters)",
  "composer.selectProjectFirst": "Select a project in the composer first",
  "composer.shortcutHints": "Composer shortcut hints",
  "composer.suggestionKeyHint": "↑↓ Select · Tab/Enter Insert · Esc Close",
  "composer.taskPlaceholder": "Describe your task... Type @ to reference files or symbols, e.g. fix state loss after login",
  "composer.teamGoalPlaceholder": "Describe the team goal… Type @ for files or symbols, / for skills",
};
