import type { MotionSpec } from "nsh";

export const MOTION = {
  fast: 120,
  base: 180,
  slow: 240,
  exit: 120,
  distance: 4,
  panelDistance: 8,
  pressScale: 0.98,
} as const;

export const FADE_IN: MotionSpec = {
  keyframes: { opacity: [0, 1] },
  duration: MOTION.fast,
  easing: "easeOut",
};

export const RISE_IN: MotionSpec = {
  keyframes: { opacity: [0, 1], translateY: [MOTION.distance, 0] },
  duration: MOTION.base,
  easing: "easeOut",
};

export const PANEL_IN: MotionSpec = {
  keyframes: { opacity: [0, 1], translateX: [MOTION.panelDistance, 0] },
  duration: MOTION.slow,
  easing: "easeOut",
};

export const GLYPH_IN: MotionSpec = {
  keyframes: { opacity: [0, 1], scale: [0.9, 1] },
  duration: MOTION.fast,
  easing: "easeOut",
};

export const CONTROL_MOTION_CLASS =
  `transition duration-[${MOTION.fast}ms] ease-out active:scale-[${MOTION.pressScale}] motion-reduce:transition-none motion-reduce:active:scale-100`;
export const COLOR_MOTION_CLASS =
  `transition-colors duration-[${MOTION.fast}ms] ease-out motion-reduce:transition-none`;

export const POPUP_MOTION_CLASS =
  `transition duration-[${MOTION.base}ms] ease-out motion-reduce:transition-none`;
export const POPUP_START_CLASS =
  "opacity-0 scale-[0.98] motion-reduce:opacity-100 motion-reduce:translate-x-0 motion-reduce:translate-y-0 motion-reduce:scale-100";
export const POPUP_END_CLASS =
  `opacity-0 scale-[0.98] duration-[${MOTION.exit}ms] ease-in motion-reduce:opacity-100 motion-reduce:translate-x-0 motion-reduce:translate-y-0 motion-reduce:scale-100`;
