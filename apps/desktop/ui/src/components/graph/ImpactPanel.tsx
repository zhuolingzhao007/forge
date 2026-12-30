import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem } from "../../types";
import { Btn, Chip, FormSelect } from "../../ui/primitives";

/** Impact tab: transitive affected files and related tests for the selected symbol. */
export function ImpactPanel(props: {
  s: Pick<GraphState, "graphBusy" | "graphDepth" | "graphImpact" | "runGraphImpact" | "setGraphDepth">
    & Pick<FilesState, "openFileReview">;
  item: () => GraphContextItem;
}) {
  const s = props.s;
  const report = () => s.graphImpact()?.report || null;
  const files = () => report()?.affected_files || [];
  const tests = () => report()?.tests || [];
  return (
    <SwitchView identity={s.graphBusy() ? "loading" : report() ? report()!.symbol.path + ":" + report()!.total_files + ":" + files().map((file) => file.path).join("|") : "empty"} preset={DETAIL_IN} testID="graph-impact-motion" class="flex-col gap-3">
      <View class="flex-row items-center gap-2 flex-wrap rounded-[10px] border border-border bg-surface px-3 py-2.5">
        <Text class="text-[12px] text-muted-foreground">传递深度</Text>
        <View style={{ width: 108 }}>
          <FormSelect
            value={s.graphDepth()}
            items={[
              { value: "1", title: "1 跳" },
              { value: "2", title: "2 跳" },
              { value: "3", title: "3 跳" },
              { value: "4", title: "4 跳" },
            ]}
            onChange={(v) => s.setGraphDepth(v)}
            accessibilityLabel="影响分析深度"
            testID="graph-depth"
          />
        </View>
        <Btn variant="pill" disabled={s.graphBusy()} onPress={() => void s.runGraphImpact()} testID="graph-impact-refresh">
          <Icon name="refresh-cw" size={11} />
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {s.graphBusy() ? "分析中…" : "重新分析"}
          </Text>
        </Btn>
        <Text class="text-[11px] text-faint flex-1">修改该符号后可能受影响的文件与测试</Text>
      </View>

      <If when={s.graphBusy() && report() === null}>
        <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="animate-spin text-accent motion-reduce:animate-none">
            <Icon name="loader-circle" size={13} />
          </View>
          <Text class="text-[12px] text-muted-foreground">正在分析「{props.item().symbol.name}」的影响范围…</Text>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-row items-center gap-2 flex-wrap rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <Chip label={`符号 ${report()!.symbol.name}`} tone="accent" />
          <Text class="text-[12px] text-muted-foreground">
            影响 {report()!.total_files} 个文件 · {tests().length} 个相关测试
          </Text>
          <If when={report()!.truncated}>
            <Chip label="已截断" tone="warning" />
          </If>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-3">
          <View class="flex-row items-center gap-1.5 pb-1">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>受影响文件</Text>
            <Chip label={`${files().length}`} />
          </View>
          <If when={files().length === 0}>
            <Text class="text-[12px] text-muted-foreground">在所选深度内未发现引用该符号的其他文件。</Text>
          </If>
          <Each of={files()} key={(file) => file.path}>
            {(file) => (
              <View
                class="flex-row items-center gap-2 rounded-[7px] px-2 py-[5px] transition duration-150 hover:bg-surface-2"
                role="button"
                accessibilityLabel={`查看文件 ${file().path}`}
                onPress={() => void s.openFileReview(file().path)}
              >
                <Chip label={`距离 ${file().distance}`} />
                <Text class="font-mono text-[11.5px] text-accent flex-1 truncate">{file().path}</Text>
                <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 200 }}>
                  {file().reason || ""}
                </Text>
              </View>
            )}
          </Each>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-3">
          <View class="flex-row items-center gap-1.5 pb-1">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>相关测试</Text>
            <Chip label={`${tests().length}`} />
          </View>
          <If when={tests().length === 0}>
            <Text class="text-[12px] text-muted-foreground">未发现引用该符号的测试文件。</Text>
          </If>
          <Each of={tests()} key="index">
            {(path) => (
              <View
                class="flex-row items-center gap-2 rounded-[7px] px-2 py-[5px] transition duration-150 hover:bg-surface-2"
                role="button"
                accessibilityLabel={`查看测试文件 ${path()}`}
                onPress={() => void s.openFileReview(path())}
              >
                <View class="text-muted-foreground">
                  <Icon name="file" size={12} />
                </View>
                <Text class="font-mono text-[11.5px] text-accent flex-1 truncate">{path()}</Text>
              </View>
            )}
          </Each>
        </View>
      </If>
    </SwitchView>
  );
}
