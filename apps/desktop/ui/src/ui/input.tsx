import { split } from "nsh";
import { Input as ShInput, Textarea as ShTextarea, type InputProps, type TextareaProps } from "nsh-shadcn";
import { Input as BaseInput, type InputProps as BaseInputProps } from "nsh/base";
import { COLOR_MOTION_CLASS } from "./motion";

export const inputClass =
  "rounded-[8px] border border-border-strong bg-surface px-2.5 text-[13px] text-foreground placeholder:text-faint focus:border-primary " + COLOR_MOTION_CLASS;

export function Input(props: InputProps) {
  return <ShInput {...props} class={inputClass + " " + (props.class ?? "")} />;
}

export function Textarea(props: TextareaProps) {
  return <ShTextarea {...props} class={inputClass + " " + (props.class ?? "")} />;
}

export type NativeInputProps = BaseInputProps & { variant?: "plain" };

/** Native editing keeps IME, selection, paste and InputRef features absent from shadcn. */
export function NativeInput(props: NativeInputProps) {
  const [local, input] = split(props, ["variant"]);
  return (
    <BaseInput
      {...input}
      class={(local.variant === "plain" ? "text-[13px] text-foreground placeholder:text-faint " + COLOR_MOTION_CLASS : inputClass + " h-8 py-1") + " " + (props.class ?? "")}
    />
  );
}
