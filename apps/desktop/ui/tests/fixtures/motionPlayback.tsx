import { mount, signal, Text, View, type MotionSpec } from "nsh";
import { NativeInput } from "../../src/ui/input";
import { EntryView, SwitchView } from "../../src/ui/MotionView";
import { Btn } from "../../src/ui/primitives";

const slide: MotionSpec = { keyframes: { translateX: [0, 200] }, duration: 1000, easing: "linear" };
const enter: MotionSpec = { keyframes: { translateX: [200, 0] }, duration: 1000, easing: "linear" };

function Draft() {
  const value = signal("");
  return <NativeInput value={value()} onChange={(e) => value.set(e.value)} testID="playback-draft" />;
}

function App() {
  const phase = signal(0);
  const entry = signal(false);
  const pressed = signal("none");
  return (
    <View class="flex-1 bg-background">
      <View class="flex-row gap-3 p-3">
        <Btn onPress={() => phase.update((n) => n + 1)} testID="playback-switch"><Text>切换阶段</Text></Btn>
        <Btn onPress={() => entry.set(true)} testID="playback-entry"><Text>入场</Text></Btn>
      </View>
      <View style={{ position: "absolute", left: 10, top: 120, width: 40, height: 40 }} onPress={() => pressed.set("near")} testID="playback-near">
        <Text>Near</Text>
      </View>
      <View style={{ position: "absolute", left: 110, top: 120, width: 40, height: 40 }} onPress={() => pressed.set("far")} testID="playback-far">
        <Text>Far</Text>
      </View>
      <If when={!entry()}>
        <SwitchView identity={phase()} preset={slide} style={{ position: "absolute", left: 0, top: 100, width: 400, height: 100 }}>
          <View class="flex-1 bg-primary" onPress={() => pressed.set("cover")}>
            <Text class="text-primary-foreground">阶段遮罩</Text>
          </View>
        </SwitchView>
      </If>
      <If when={entry()}>
        <EntryView preset={enter} style={{ position: "absolute", left: 0, top: 100, width: 400, height: 100 }}>
          <View class="flex-1 bg-primary" onPress={() => pressed.set("cover")}>
            <Text class="text-primary-foreground">入场遮罩</Text>
          </View>
        </EntryView>
      </If>
      <SwitchView identity={phase()} style={{ position: "absolute", left: 10, top: 240, width: 340 }}>
        <Draft />
      </SwitchView>
      <View style={{ position: "absolute", left: 10, top: 310 }}>
        <Text>{"Pressed: " + pressed()}</Text>
      </View>
    </View>
  );
}

mount(App);
