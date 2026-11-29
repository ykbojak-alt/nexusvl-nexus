



import { AiTranscribeAudioIcon, ArrowDown01Icon, CheckmarkCircle02Icon } from "@hugeicons/core-free-icons";
import type { ReactNode } from "react";
import { t } from "@/i18n";
import bbb from "@/assets/img/onboarding/bbb-frank.jpg";
import edEmo from "@/assets/img/onboarding/ed-emo-proog.jpg";
import sintel from "@/assets/img/onboarding/sintel-1.jpg";
import tos from "@/assets/img/onboarding/tos-01.jpg";
import { NexusVLLogo, Icon, ProgressBar } from "@/parts";

export type Art = { image: string;                                           at?: string; Scene: () => ReactNode };


const save: Art = {
  image: bbb,
  at: "center 38%",
  Scene: () => (
    <>
      <div className="cp-frag cp-ob-f-input">
        <span className="mono">youtube.com/watch?v=aqz-KE-bpKQ</span>
        <span className="send">
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round">
            <path d="M12 19V5M5 12l7-7 7 7" />
          </svg>
        </span>
      </div>
      <div className="cp-frag cp-ob-f-job">
        <img src={bbb} alt="" />
        <div>
          <b>Big Buck Bunny · 1080p</b>
          <ProgressBar p={0.42} />
        </div>
      </div>
    </>
  ),
};


const browser: Art = {
  image: sintel,
  at: "center 30%",
  Scene: () => (
    <>
      <div className="cp-ob-f-xbar">
        <span className="cp-ob-f-xbtn">
          <NexusVLLogo size={20} />
          {t("Download")}
          <Icon icon={ArrowDown01Icon} size={13} />
        </span>
        <span className="cp-ob-f-xbtn plain">{t("Send to AI")}</span>
      </div>
      <div className="cp-frag cp-ob-f-xmenu">
        <div className="item hl">
          <span>
            1080p<small>MP4</small>
          </span>
          <span className="size">{t("~{size}", { size: "312 MB" })}</span>
        </div>
        <div className="item">
          <span>
            720p<small>MP4</small>
          </span>
          <span className="size">{t("~{size}", { size: "158 MB" })}</span>
        </div>
      </div>
    </>
  ),
};


const whisper: Art = {
  image: edEmo,
  at: "center 32%",
  Scene: () => (
    <>
      <div className="cp-frag cp-ob-f-task">
        <div className="row">
          <Icon icon={AiTranscribeAudioIcon} size={15} />
          <b>{t("Transcribing§legacy-71c9232c")}</b>
          <span className="num">62%</span>
        </div>
        <ProgressBar p={0.62} />
      </div>
      <div className="cp-frag cp-ob-f-lines">
        <div>
          <span className="mono">00:12</span>
          {t("Stay close. Don't look back.")}
        </div>
        <div>
          <span className="mono">00:15</span>
          {t("Where are we going?")}
        </div>
      </div>
    </>
  ),
};


const agent: Art = {
  image: tos,
  at: "center 40%",
  Scene: () => (
    <div className="cp-frag cp-ob-f-ready">
      <div className="row">
        <Icon icon={CheckmarkCircle02Icon} size={16} />
        {t("Ready and copied to the clipboard")}
      </div>
      <div className="sub">{t("Transcript · {n} key frames · context.md", { n: 7 })}</div>
    </div>
  ),
};

export const ART = { save, browser, whisper, agent };
