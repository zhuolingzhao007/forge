import { signal } from "nsh";
import type { InputRef } from "nsh";
import type { AppState } from "../../store";
import { Composer } from "../Composer";

/** Team composer: reuses the shared Composer with team draft, attachments and per-team selectors. */
export function TeamComposer(props: { s: AppState }) {
  const s = props.s;
  const inputRef = signal<InputRef>();
  return (
    <Composer
      s={s}
      draft={s.teamGoal}
      inputRef={inputRef}
      placeholder="描述团队目标，可附上参考图片或长文本… 例如：为订单模块补充取消功能"
      submitLabel="生成团队计划"
      submitIcon="list"
      busy={s.teamPlanning}
      canStop={false}
      busyLabel="规划中…"
      onSend={() => void s.generateTeamPlan()}
      enableSlash={false}
      model={s.teamModel}
      onModelChange={(v) => s.teamModel.set(v)}
      thinking={s.teamThinkingLevel}
      onThinkingChange={(v) => s.teamThinkingLevel.set(v)}
      policy={s.teamApprovalPolicy}
      onPolicyChange={(v) => s.teamApprovalPolicy.set(v)}
      locked={() => s.teamRunning() || s.teamPlanning()}
      attachments={{
        list: s.teamAttachments,
        remove: s.removeTeamAttachment,
        pickFiles: s.teamPickFiles,
        pickImages: s.teamPickImages,
        pasteClipboard: s.teamPasteClipboard,
        handlePaste: s.teamHandlePaste,
      }}
      idPrefix="team-"
    />
  );
}
