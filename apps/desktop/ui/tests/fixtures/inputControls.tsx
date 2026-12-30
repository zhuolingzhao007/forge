import { mount, signal, Text, View, type InputRef } from "nsh";
import { Window } from "nsh/desktop";
import { Input, NativeInput, Textarea } from "../../src/ui/input";
import { Btn } from "../../src/ui/primitives";

const BUTTON_SAMPLES = [
  { id: "suggest", variant: "suggest", active: false },
  { id: "pill", variant: "pill", active: false },
  { id: "pill-active", variant: "pill", active: true },
  { id: "nav", variant: "nav", active: false },
  { id: "nav-active", variant: "nav", active: true },
  { id: "item", variant: "item", active: false },
  { id: "item-active", variant: "item", active: true },
] as const;

function InputControls() {
  const text = signal("");
  const lines = signal("");
  const secret = signal("");
  const native = signal("");
  const submitted = signal("");
  const pastes = signal(0);
  const composing = signal(false);
  const nativeRef = signal<InputRef>();
  return (
    <View class="flex-1 flex-col gap-4 p-8 bg-background">
      <Input value={text()} onChange={(e) => text.set(e.value)} onSubmit={(e) => submitted.set(e.value)} accessibilityLabel="单行输入" testID="shared-input" />
      <Textarea value={lines()} onChange={(e) => lines.set(e.value)} accessibilityLabel="多行输入" testID="shared-textarea" style={{ height: 100 }} />
      <Input type="password" value={secret()} onChange={(e) => secret.set(e.value)} accessibilityLabel="私密输入" testID="shared-password" />
      <NativeInput
        variant="plain"
        ref={nativeRef}
        value={native()}
        onChange={(e) => native.set(e.value)}
        onPaste={() => pastes.update((value) => value + 1)}
        onCompositionChange={(e) => composing.set(e.composing)}
        pasteBehavior="report"
        autoCorrect={false}
        autoCapitalize="none"
        accessibilityLabel="原生编辑"
        testID="shared-native-input"
        style={{ height: 36 }}
      />
      <View class="flex-row gap-3">
        <Btn testID="shared-input-reset" onPress={() => { text.set("reset"); lines.set("first\nsecond"); secret.set("new-secret"); native.set("abc"); }}><Text>更新输入</Text></Btn>
        <Btn testID="shared-native-replace" onPress={() => { nativeRef()?.focus(); nativeRef()?.setSelection(1, 2); nativeRef()?.insertText("Z"); }}><Text testID="shared-native-replace-text">替换选区</Text></Btn>
      </View>
      <View class="flex-row flex-wrap gap-2">
        <Each of={BUTTON_SAMPLES} key={(sample) => sample.id}>
          {(sample) => (
            <Btn variant={sample().variant} active={sample().active} testID={"button-" + sample().id} style={{ width: 100 }}>
              <Text testID={"button-text-" + sample().id}>{sample().id}</Text>
            </Btn>
          )}
        </Each>
      </View>
      <View class="flex-row gap-2">
        <View testID="button-foreground"><Text class="text-foreground">前景</Text></View>
        <View testID="button-accent"><Text class="text-accent">选中前景</Text></View>
      </View>
      <Text testID="shared-input-submitted">{submitted()}</Text>
      <Text testID="shared-input-pastes">{String(pastes())}</Text>
      <Text testID="shared-input-composing">{String(composing())}</Text>
    </View>
  );
}

mount(() => <Window id="main"><InputControls /></Window>);
