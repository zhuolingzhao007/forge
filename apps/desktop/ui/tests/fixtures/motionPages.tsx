import { mount, signal, Text, View } from "nsh";
import { Input } from "../../src/ui/input";
import { Window } from "nsh/desktop";
import { PageOutlet, type Page } from "../../src/ui/PageOutlet";
import { Btn } from "../../src/ui/primitives";

function DraftPage(props: { title: string }) {
  const draft = signal("");
  return (
    <View class="flex-1 flex-col gap-4 p-8 bg-surface">
      <Text class="text-[22px] text-foreground">{props.title}</Text>
      <Text class="text-[13px] text-muted-foreground">切换页面时只保留当前页面，草稿随页面释放。</Text>
      <Input testID="motion-page-draft" accessibilityLabel="页面草稿" value={draft()} onChange={(e) => draft.set(e.value)} />
    </View>
  );
}

function MotionPages() {
  const active = signal<"workspace" | "detail">("workspace");
  const pages: Record<"workspace" | "detail", Page> = {
    workspace: { render: () => <DraftPage title="工作区" /> },
    detail: { render: () => <DraftPage title="执行详情" /> },
  };
  return (
    <View class="flex-1 flex-col bg-background" style={{ height: "100%", minHeight: 0 }}>
      <View class="flex-row gap-3 p-4 border-b border-border">
        <Btn testID="motion-nav-workspace" onPress={() => active.set("workspace")}><Text>工作区</Text></Btn>
        <Btn testID="motion-nav-detail" onPress={() => active.set("detail")}><Text>执行详情</Text></Btn>
      </View>
      <PageOutlet active={active} pages={pages} />
    </View>
  );
}

mount(() => <Window id="main"><MotionPages /></Window>);
