


import type agent from "./locales/en/agent.json";
import type common from "./locales/en/common.json";
import type downloads from "./locales/en/downloads.json";
import type extension from "./locales/en/extension.json";
import type library from "./locales/en/library.json";
import type onboarding from "./locales/en/onboarding.json";
import type popup from "./locales/en/popup.json";
import type settings from "./locales/en/settings.json";

export type Key =
  | keyof typeof agent
  | keyof typeof common
  | keyof typeof downloads
  | keyof typeof extension
  | keyof typeof library
  | keyof typeof onboarding
  | keyof typeof popup
  | keyof typeof settings;
