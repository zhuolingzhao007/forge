import { Text, View } from "nsh";
import type { AppState } from "../../store";
import type { SettingsDraft } from "./draft";
import { Divider, PathRow, Section, ShortcutRow } from "./parts";

export function DataTab(props: { s: AppState; draft: SettingsDraft }) {
  const s = props.s;
  const d = props.draft;

  const openFolder = async (path: string) => {
    d.openErr.set("");
    const err = await s.openPath(path);
    if (err) d.openErr.set("打开目录失败: " + err);
  };

  return (
    <View class="flex-col gap-4">
      <Section title="存储位置" icon="database">
        <PathRow
          label="数据目录（数据库、会话、附件）"
          path={() => s.dataDir()}
          onOpen={() => void openFolder(s.dataDir())}
          openTestID="settings-open-data"
        />
        <PathRow
          label="当前项目"
          path={() => (s.project() ? s.project()!.root : "")}
          onOpen={s.project() ? () => void openFolder(s.project()!.root) : undefined}
          openTestID="settings-open-project"
        />
        <PathRow label="Pi 配置目录（模型与凭据）" path={() => s.piDir()} />
        <If when={d.openErr() !== ""}>
          <Text class="text-[11.5px] text-danger">{d.openErr()}</Text>
        </If>
      </Section>
      <Divider />
      <Section title="关于">
        <View class="flex-row gap-2">
          <View class="flex-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="text-[11px] text-muted-foreground">桌面端版本</Text>
            <Text class="text-[12.5px] text-foreground pt-0.5" style={{ fontWeight: 550 }}>
              Forge Desktop {s.appVersion() || "0.1.0"}
            </Text>
          </View>
          <View class="flex-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="text-[11px] text-muted-foreground">运行时</Text>
            <Text class="text-[12.5px] text-foreground pt-0.5" style={{ fontWeight: 550 }}>
              Pi Node 子进程 · {s.models().length} 个模型
            </Text>
          </View>
        </View>
      </Section>
      <Divider />
      <Section title="快捷键">
        <View class="flex-col gap-1.5">
          <ShortcutRow label="发送消息" keys={[["Enter"]]} />
          <ShortcutRow label="换行" keys={[["Shift", "Enter"]]} />
          <ShortcutRow label="关闭弹窗" keys={[["Esc"]]} />
        </View>
      </Section>
    </View>
  );
}
