import { colorScheme, setColorScheme, Text, View } from "nsh";
import { Badge, Button, Select } from "nsh-shadcn";
import type { AppState } from "../store";

export function TopBar(props: { state: AppState }) {
  const s = props.state;
  const items = () => [
    { value: "auto", title: "Auto · 首个可用模型" },
    ...s.models().map((m) => ({ value: `${m.provider}::${m.id}`, title: `${m.provider} / ${m.id}` })),
  ];
  return (
    <View class="flex-row items-center gap-2 border-b border-border bg-card px-3" style={{ height: 48, flexShrink: 0 }}>
      <View class="flex-row items-center gap-2">
        <View class="items-center justify-center rounded-md bg-primary" style={{ width: 24, height: 24 }}>
          <Text class="text-xs font-bold text-primary-foreground">F</Text>
        </View>
        <Text class="text-base font-semibold text-foreground">Forge</Text>
      </View>
      <Button
        label={s.project() ? `项目 · ${s.project()!.name}` : "选择项目"}
        variant="outline"
        size="sm"
        onPress={() => void s.openProject()}
      />
      <View style={{ width: 240 }}>
        <If when={s.models().length > 0} else={<Text class="text-xs text-muted-foreground">加载模型…</Text>}>
          <Select
            items={items()}
            value={s.model()}
            onValueChange={(e) => s.model.set(e.value || "auto")}
            placeholder="选择模型"
          />
        </If>
      </View>
      <View class="flex-1" />
      <Badge label={s.busy() ? "执行中" : "Runtime 就绪"} variant={s.busy() ? "default" : "secondary"} />
      <Button
        label={colorScheme() === "dark" ? "浅色" : "深色"}
        variant="ghost"
        size="sm"
        onPress={() => setColorScheme(colorScheme() === "dark" ? "light" : "dark")}
      />
      <Button label="设置" icon="settings" variant="ghost" size="sm" onPress={() => s.settingsOpen.set(true)} />
    </View>
  );
}
