import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { NativeInput } from "../../src/ui/input";
import { ChoicePopover, OptionRow } from "../../src/ui/choice";

function PopoverLayoutFixture() {
  const open = signal(true);
  const value = signal("");
  return (
    <Window id="main">
      <View class="w-full flex-col justify-end bg-background" style={{ height: "100%" }}>
        <View class="flex-row items-center px-4" style={{ height: 40 }}>
          <ChoicePopover
            open={open()}
            onOpenChange={(next) => open.set(next)}
            placement="top"
            width={320}
            listMaxHeight={280}
            title="Fixture Popover"
            headerExtra={
              <NativeInput
                value={value()}
                onChange={(e) => value.set(e.value)}
                placeholder="搜索选项"
                testID="model-search"
              />
            }
            footerNote="Footer note text that is intentionally long enough to wrap onto at least three lines inside a narrow popup panel for layout verification."
            trigger={
              <View class="rounded-lg border border-border px-3 py-1.5" testID="fixture-trigger">
                <ChoiceLabel />
              </View>
            }
          >
            <Each of={Array.from({ length: 30 }, (_, i) => i)} key={(i: number) => String(i)}>
              {(i: () => number) => (
                <OptionRow
                  title={`Option ${i()}`}
                  description={`Description line for option ${i()}`}
                  testID={`fixture-option-${i()}`}
                  onPress={() => {}}
                />
              )}
            </Each>
          </ChoicePopover>
        </View>
      </View>
    </Window>
  );
}

function ChoiceLabel() {
  return <Text class="text-xs">打开弹窗</Text>;
}

mount(() => <PopoverLayoutFixture />);
