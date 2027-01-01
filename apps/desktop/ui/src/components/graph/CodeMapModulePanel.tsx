import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapEdge, CodeMapExternalRef, CodeMapNode } from "../../api/generated";
import { OTHER_MAP_NODE_ID, codeMapNodeLabel, relatedMapNodes } from "../../lib/codeMapModel";
import { t } from "../../i18n";
import { Btn, Chip } from "../../ui/primitives";
import { CopyButton } from "../../ui/copy";
import { CodeMapSection } from "./CodeMapSection";
import { CodeMapLinkRow } from "./CodeMapLinkRow";

function ExternalDepRows(props: { items: CodeMapExternalRef[] }) {
  return (
    <Each of={props.items} key={(ext) => ext.node_id}>
      {(ext) => (
        <View class="flex-row items-center gap-2 px-1 py-0.5">
          <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">{ext().label}</Text>
          <Chip label={`${ext().count}`} />
        </View>
      )}
    </Each>
  );
}

/** Module/group inspector panel: summary, upstream/downstream, external deps, checks and entry files. */
export function CodeMapModulePanel(props: {
  node: CodeMapNode;
  nodes: CodeMapNode[];
  edges: CodeMapEdge[];
  summary: string;
  sourceLabel: string | null;
  staleAi: boolean;
  onSelectNode: (id: string) => void;
  onDrill: (path: string) => void;
  onOpenFile: (path: string) => void;
  onDiscuss: (node: CodeMapNode) => void;
}) {
  const upstream = () => relatedMapNodes(props.nodes, props.edges, props.node.id, "upstream");
  const downstream = () => relatedMapNodes(props.nodes, props.edges, props.node.id, "downstream");
  const externalOut = () => props.node.external_deps.filter((d) => d.direction === "out");
  const externalIn = () => props.node.external_deps.filter((d) => d.direction === "in");

  return (
    <View class="flex-col gap-2.5">
      <View class="rounded-[10px] border border-border bg-background p-3 flex-col gap-2">
        <View class="flex-row items-center gap-1.5">
          <Text class="text-[14px] text-foreground flex-1" style={{ fontWeight: 650 }}>
            {codeMapNodeLabel(props.node)}
          </Text>
          <If when={props.node.cyclic}>
            <Chip label={t("graph.mapCyclic")} tone="warning" />
          </If>
        </View>
        <Text class="font-mono text-[11px] text-muted-foreground">{props.node.path}</Text>
        <View class="rounded-[8px] bg-surface px-2.5 py-2 flex-col gap-1.5">
          <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>{props.summary}</Text>
          <View class="flex-row items-center gap-1.5 flex-wrap">
            <If when={props.sourceLabel !== null && props.sourceLabel !== ""}>
              <Chip label={props.sourceLabel || ""} tone="accent" />
            </If>
            <If when={props.staleAi}>
              <Chip label={t("graph.mapAiStale")} tone="warning" />
            </If>
          </View>
        </View>
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Chip label={t("graph.mapFilesCount", { n: props.node.file_count })} />
          <Chip label={t("graph.mapTestsCount", { n: props.node.test_file_count })} />
          <If when={props.node.id !== OTHER_MAP_NODE_ID && props.node.kind !== "file"}>
            <Btn variant="pill" onPress={() => props.onDrill(props.node.path)}>
              <Text class="text-[11px] text-foreground">{t("graph.mapDrill")}</Text>
            </Btn>
          </If>
        </View>
      </View>

      <CodeMapSection title={t("graph.mapUpstreamTitle")} count={upstream().length}>
        <Each of={upstream()} key={(u) => u.id}>
          {(u) => (
            <CodeMapLinkRow
              label={codeMapNodeLabel(u())}
              testID={"code-map-upstream-" + u().id}
              onPress={() => props.onSelectNode(u().id)}
            />
          )}
        </Each>
      </CodeMapSection>

      <CodeMapSection title={t("graph.mapDownstreamTitle")} count={downstream().length}>
        <Each of={downstream()} key={(d) => d.id}>
          {(d) => (
            <CodeMapLinkRow
              label={codeMapNodeLabel(d())}
              testID={"code-map-downstream-" + d().id}
              onPress={() => props.onSelectNode(d().id)}
            />
          )}
        </Each>
      </CodeMapSection>

      <If when={externalOut().length > 0}>
        <CodeMapSection title={t("graph.mapExternalOut")}>
          <ExternalDepRows items={externalOut()} />
        </CodeMapSection>
      </If>

      <If when={externalIn().length > 0}>
        <CodeMapSection title={t("graph.mapExternalIn")}>
          <ExternalDepRows items={externalIn()} />
        </CodeMapSection>
      </If>

      <CodeMapSection
        title={t("graph.mapCommandsTitle")}
        action={
          props.node.commands.length > 0 ? (
            <CopyButton
              text={() =>
                props.node.commands
                  .slice(0, 3)
                  .map((cmd) => {
                    const runCmd = [cmd.program, ...cmd.args].join(" ");
                    return cmd.cwd && cmd.cwd !== "." ? `cd ${cmd.cwd} && ${runCmd}` : runCmd;
                  })
                  .join("\n")
              }
              label={t("action.copy")}
              testID="code-map-copy-verify"
            />
          ) : undefined
        }
      >
        <If when={props.node.commands.length === 0}>
          <Text class="text-[11px] text-muted-foreground px-1" style={{ lineHeight: 16 }}>
            {t("graph.mapNoCommands")}
          </Text>
        </If>
        <Each of={props.node.commands.slice(0, 3)} key={(c) => c.program + c.args.join(" ") + c.cwd}>
          {(cmd) => (
            <View class="rounded-[7px] bg-surface px-2 py-1.5 flex-col gap-1">
              <Text class="font-mono text-[11px] text-foreground">
                {[cmd().program, ...cmd().args].join(" ")}
              </Text>
              <View class="flex-row items-center gap-1.5">
                <Text class="font-mono text-[10px] text-muted-foreground flex-1 truncate">{cmd().cwd}</Text>
                <Chip
                  label={cmd().available ? t("status.availableTitle") : t("graph.mapCmdUnavailable")}
                  tone={cmd().available ? "success" : "warning"}
                />
              </View>
            </View>
          )}
        </Each>
      </CodeMapSection>

      <If when={props.node.top_files.length > 0}>
        <CodeMapSection title={t("graph.mapTopFilesTitle")}>
          <Each of={props.node.top_files.slice(0, 5)} key={(f) => f}>
            {(f, index) => (
              <CodeMapLinkRow
                label={f()}
                testID={"code-map-top-file-" + index()}
                onPress={() => props.onOpenFile(f())}
              />
            )}
          </Each>
        </CodeMapSection>
      </If>

      <Btn variant="primary" onPress={() => props.onDiscuss(props.node)} testID="code-map-discuss">
        <Icon name="message-square" size={12} />
        <Text class="text-[11.5px] text-primary-foreground">{t("graph.mapDiscuss")}</Text>
      </Btn>
    </View>
  );
}
