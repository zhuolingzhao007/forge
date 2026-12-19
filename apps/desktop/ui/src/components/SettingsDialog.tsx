import { View } from "nsh";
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
  return (
    <Dialog open={s.settingsOpen()} onOpenChange={(e) => s.settingsOpen.set(e.open)}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle text="设置" />
          <DialogDescription text="模型与凭据沿用 Pi 配置（~/.pi/agent/models.json、auth.json）。" />
        </DialogHeader>
        <View class="flex-col gap-3">
          <Field>
            <FieldLabel label="数据目录" />
            <Input value={s.dataDir()} readonly />
          </Field>
          <Field>
            <FieldLabel label="已配置模型数" />
            <Input value={String(s.models().length)} readonly />
          </Field>
          <Field>
            <FieldLabel label="审批策略" />
            <Input value="项目内写入自动允许（ToolGateway 仍限制路径越界与哈希冲突）" readonly />
          </Field>
        </View>
        <DialogFooter>
          <Button label="关闭" variant="outline" onPress={() => s.settingsOpen.set(false)} />
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
