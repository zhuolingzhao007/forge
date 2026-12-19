import { signal, Text, View } from "nsh";
import { Badge, Select } from "nsh-shadcn";
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Field,
  FieldLabel,
  Input,
} from "nsh-shadcn";
import type { AppState } from "../store";

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const provider = signal("all");
  const providerItems = () => {
    const names = Array.from(new Set(s.models().map((m) => m.provider)));
    return [
      { value: "all", title: "全部 Provider" },
      ...names.map((n) => ({ value: n, title: n })),
    ];
  };
  const filtered = () => s.models().filter((m) => provider() === "all" || m.provider === provider());
  return (
    <Dialog open={s.settingsOpen()} onOpenChange={(e) => s.settingsOpen.set(e.open)}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle text="设置" />
          <DialogDescription text="模型与凭据沿用 Pi 配置（~/.pi/agent/models.json、auth.json）。" />
        </DialogHeader>
        <View class="flex-col gap-3">
          <Field>
            <FieldLabel label="Provider 筛选" />
            <Select
              items={providerItems()}
              value={provider()}
              onValueChange={(e) => provider.set(e.value || "all")}
              placeholder="全部 Provider"
            />
          </Field>
          <View class="flex-col gap-1.5">
            <Text class="text-xs font-medium text-muted-foreground">可用模型（来自 ~/.pi/agent/models.json：{s.models().length} 个）</Text>
            <View class="flex-row flex-wrap gap-1.5">
              <Each of={filtered().slice(0, 20)} key={(m) => m.provider + "::" + m.id}>
                {(m) => (
                  <View onPress={() => { s.model.set(m().provider + "::" + m().id); s.settingsOpen.set(false); }}>
                    <Badge label={m().provider + " / " + m().id} variant={s.model() === m().provider + "::" + m().id ? "default" : "secondary"} />
                  </View>
                )}
              </Each>
            </View>
          </View>
          <Field>
            <FieldLabel label="数据目录" />
            <Input value={s.dataDir()} readonly />
          </Field>
          <Field>
            <FieldLabel label="当前选择模型" />
            <Input value={s.model()} readonly />
          </Field>
          <Field>
            <FieldLabel label="审批策略" />
            <Input value="项目内写入自动允许（ToolGateway 仍限制路径越界与哈希冲突）" readonly />
          </Field>
        </View>
        <DialogFooter>
          <Button label="刷新模型" variant="secondary" onPress={() => void s.refreshBootstrap()} />
          <Button label="关闭" variant="outline" onPress={() => s.settingsOpen.set(false)} />
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
