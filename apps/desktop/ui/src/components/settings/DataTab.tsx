import { keymap, signal, Text, View } from "nsh";
import { formatBytes } from "../../lib/settings";
import type { AppState } from "../../store";
import { projectPathLabel } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { Icon } from "ui-native";
import { GroupSection, InlineAlert, PathRow, SettingRow, SettingsPage, ShortcutRow } from "./parts";

export function DataTab(props: { s: AppState }) {
  const s = props.s;
  const openErr = signal("");

  const openFolder = async (path: string) => {
    openErr.set("");
    const err = await s.openPath(path);
    if (err) openErr.set("打开失败: " + err);
  };

  const totalDirBadge = () => {
    const si = s.systemInfo();
    if (!si) return "";
    const dirs = si.dirSizes || {};
    const sum = Object.values(dirs).reduce((a, b) => a + (Number(b) || 0), 0) + (Number(si.dbBytes) || 0);
    return formatBytes(sum);
  };

  const dbBadgeNote = () => {
    const si = s.systemInfo();
    if (!si) return undefined;
    return `合计占用包含数据库（${formatBytes(Number(si.dbBytes) || 0)}）以及 sessions / attachments / checkpoints / objects / exports 子目录。`;
  };

  const diagRows = () => {
    const si = s.systemInfo();
    const provCount = si ? Number(si.providerCount || 0) : s.providers().length;
    const okProvCount = si ? Number(si.configuredProviderCount || 0) : s.providers().filter((p) => p.configured).length;
    const modelErr = s.modelConfigError() || si?.modelConfigError || null;
    return [
      {
        name: "后端与数据库",
        detail: s.backendOk() ? "已连接" : "后端未连接",
        ok: s.backendOk(),
        warnOnly: false,
        chip: s.backendOk() ? "正常" : "未连接",
      },
      {
        name: "Pi 运行时",
        detail: !si ? "读取中…" : si.piRuntimeOk ? "dist/main.js 已构建" : "未找到 dist/main.js，需运行 pnpm build:runtime",
        ok: !!si?.piRuntimeOk,
        warnOnly: false,
        chip: !si ? "读取中" : si.piRuntimeOk ? "正常" : "未构建",
      },
      {
        name: "Node 运行时",
        detail: !si ? "读取中…" : si.nodeDetail || (si.nodeOk ? "可用" : "未找到 node"),
        ok: !!si?.nodeOk,
        warnOnly: false,
        chip: !si ? "读取中" : si.nodeOk ? "正常" : "未找到",
      },
      {
        name: "模型与凭据",
        detail: modelErr ? "模型配置文件读取失败" : `${provCount} 个供应商 · ${okProvCount} 个已配置凭据`,
        ok: !modelErr,
        warnOnly: false,
        chip: modelErr ? "需处理" : "正常",
      },
      {
        name: "LayerFS 工作区隔离",
        detail: !si ? "读取中…" : si.layerfsDetail || (si.layerfsOk ? "已找到 layerfs" : "未找到 layerfs / layerfs-daemon"),
        ok: !!si?.layerfsOk,
        warnOnly: true,
        chip: !si ? "读取中" : si.layerfsOk ? "正常" : "未找到",
      },
    ];
  };

  const settingsShortcutKeys = () => {
    try {
      const label = keymap.label("mod+,");
      return label ? [label] : ["⌘,"];
    } catch {
      return ["Ctrl", ","];
    }
  };

  return (
    <SettingsPage
      title="数据与诊断"
      description="存储位置与占用、运行环境检查和键盘快捷键。"
    >
      <GroupSection title="存储位置" icon="hard-drive" footnote={dbBadgeNote()}>
        <PathRow
          label="数据目录"
          path={() => s.systemInfo()?.dataDir || s.dataDir()}
          badge={totalDirBadge}
          onOpen={() => void openFolder(s.systemInfo()?.dataDir || s.dataDir())}
          openTestID="settings-open-data"
        />
        <View class="border-t border-border">
          <PathRow
            label="Pi 配置目录"
            path={() => s.systemInfo()?.piDir || s.piDir()}
            onOpen={() => void openFolder(s.systemInfo()?.piDir || s.piDir())}
          />
        </View>
        <View class="border-t border-border">
          <PathRow
            label="当前项目目录"
            path={() => projectPathLabel(s.project()?.root || "")}
            onOpen={s.project() && s.projectOverview()?.phase !== "unavailable" ? () => void openFolder(s.project()!.root) : undefined}
            openTestID="settings-open-project"
          />
        </View>
        <View class="border-t border-border">
          <PathRow
            label="界面设置文件"
            path={() => s.systemInfo()?.uiSettingsPath || ((s.dataDir() || "~/.forge") + "/ui-settings.json")}
            onOpen={() => void openFolder(s.systemInfo()?.uiSettingsPath || ((s.dataDir() || "") + "/ui-settings.json"))}
            openLabel="用默认编辑器打开"
            openTestID="settings-open-settings-file"
          />
        </View>
      </GroupSection>
      <If when={openErr() !== ""}>
        <InlineAlert tone="danger" text={openErr()} onDismiss={() => openErr.set("")} />
      </If>

      <GroupSection
        title="运行环境与诊断"
        icon="circle-check"
        action={
          <View class="flex-row items-center gap-2">
            <Text class="text-[11.5px] text-faint">{s.systemInfoBusy() ? "正在检查…" : s.systemInfo() ? "已完成本地检查" : "尚未检查"}</Text>
            <Btn variant="pill" disabled={s.systemInfoBusy()} onPress={() => void s.loadSystemInfo()} testID="settings-refresh-diag">
              <Icon name="refresh-cw" size={12} />
              <Text class="text-[11.5px] text-foreground">重新检查</Text>
            </Btn>
          </View>
        }
      >
        <View class="flex-row items-center gap-2 px-3.5 py-2.5 bg-surface-2">
          <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>Forge Desktop</Text>
          <Chip label={`v${s.appVersion() || "0.1.0"}`} />
          <Text class="text-[11.5px] text-muted-foreground">Pi Node 子进程运行时</Text>
        </View>
        <Each of={diagRows()} key={(r) => r.name}>
          {(r) => (
            <View class="flex-row items-center gap-2.5 px-3.5 py-2.5 border-t border-border" style={{ minHeight: 44 }}>
              <View class={r().ok ? "text-success" : "text-warning"} style={{ flexShrink: 0 }}>
                <Icon name={r().ok ? "circle-check" : "circle-alert"} size={14} />
              </View>
              <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550, flexShrink: 0 }}>{r().name}</Text>
              <Text class="text-[12px] text-muted-foreground flex-1 truncate" style={{ minWidth: 0 }}>{r().detail}</Text>
              <Chip label={r().chip} tone={r().ok ? "success" : r().warnOnly ? "warning" : "danger"} />
            </View>
          )}
        </Each>
      </GroupSection>
      <If when={s.systemInfoError() !== ""}>
        <InlineAlert tone="danger" text={s.systemInfoError()}>
          <Btn variant="pill" style={{ height: 26 }} onPress={() => void s.loadSystemInfo()} testID="settings-diag-retry">
            <Text class="text-[11.5px] text-foreground">重试检查</Text>
          </Btn>
        </InlineAlert>
      </If>
      <If when={!!(s.modelConfigError() || s.systemInfo()?.modelConfigError)}>
        <InlineAlert
          tone="danger"
          text={`模型配置错误：${s.modelConfigError() || s.systemInfo()?.modelConfigError || ""}`}
        >
          <Btn variant="pill" style={{ height: 26 }} onPress={() => void openFolder(s.piDir())} testID="settings-diag-open-pi">
            <Text class="text-[11.5px] text-foreground">打开 Pi 配置目录</Text>
          </Btn>
        </InlineAlert>
      </If>

      <GroupSection title="键盘快捷键" icon="terminal">
        <ShortcutRow label="打开设置" keys={settingsShortcutKeys()} />
        <ShortcutRow label="发送消息" keys={["Enter"]} divided />
        <ShortcutRow label="输入框换行" keys={["Shift", "Enter"]} divided />
        <ShortcutRow label="切换 / 技能与 @ 引用候选" keys={["↑", "↓"]} divided />
        <ShortcutRow label="插入选中的候选" keys={["Tab"]} divided />
        <ShortcutRow label="关闭弹窗 / 收起候选面板" keys={["Esc"]} divided />
      </GroupSection>
    </SettingsPage>
  );
}
