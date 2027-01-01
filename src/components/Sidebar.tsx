import React, { lazy } from "react";
import { SideNav, SideNavItem } from "@astryxdesign/core/SideNav";
import { useTranslation } from "react-i18next";
import { ChartBarIcon } from "@phosphor-icons/react/dist/csr/ChartBar";
import { ClockCounterClockwiseIcon } from "@phosphor-icons/react/dist/csr/ClockCounterClockwise";
import { CloudIcon } from "@phosphor-icons/react/dist/csr/Cloud";
import { FlaskIcon } from "@phosphor-icons/react/dist/csr/Flask";
import { GearSixIcon } from "@phosphor-icons/react/dist/csr/GearSix";
import { InfoIcon } from "@phosphor-icons/react/dist/csr/Info";
import { MicrophoneIcon } from "@phosphor-icons/react/dist/csr/Microphone";
import { StarIcon } from "@phosphor-icons/react/dist/csr/Star";
import { UsersThreeIcon } from "@phosphor-icons/react/dist/csr/UsersThree";
import type { Icon } from "@phosphor-icons/react/dist/lib/types";
import type { AppSettings } from "@/bindings";
import { openProjectPage } from "@/lib/projectPage";
import MurmurTextLogo from "./icons/MurmurTextLogo";
import { useSettingsValue } from "../hooks/useSettings";
import {
  GeneralSettings,
  AdvancedSettings,
  DebugSettings,
  AboutSettings,
  TranscriptionSettings,
} from "./settings";

// Loaded on first open: the window paints General without them.
const HistorySettings = lazy(() =>
  import("./settings/history/HistorySettings").then((module) => ({
    default: module.HistorySettings,
  })),
);
const MeetingsPage = lazy(() =>
  import("./meetings/MeetingsPage").then((module) => ({
    default: module.MeetingsPage,
  })),
);
const InsightsSettings = lazy(() =>
  import("./settings/insights/InsightsSettings").then((module) => ({
    default: module.InsightsSettings,
  })),
);

interface SectionConfig {
  labelKey: string;
  icon: Icon;
  component: React.ComponentType;
  enabled: (settings: AppSettings | null) => boolean;
}

export const SECTIONS_CONFIG = {
  general: {
    labelKey: "sidebar.general",
    icon: MicrophoneIcon,
    component: GeneralSettings,
    enabled: () => true,
  },
  transcription: {
    labelKey: "sidebar.transcription",
    icon: CloudIcon,
    component: TranscriptionSettings,
    enabled: () => true,
  },
  history: {
    labelKey: "sidebar.history",
    icon: ClockCounterClockwiseIcon,
    component: HistorySettings,
    enabled: () => true,
  },
  meetings: {
    labelKey: "sidebar.meetings",
    icon: UsersThreeIcon,
    component: MeetingsPage,
    enabled: (settings) => settings?.meetings_enabled ?? false,
  },
  insights: {
    labelKey: "sidebar.insights",
    icon: ChartBarIcon,
    component: InsightsSettings,
    enabled: () => true,
  },
  advanced: {
    labelKey: "sidebar.advanced",
    icon: GearSixIcon,
    component: AdvancedSettings,
    enabled: () => true,
  },
  debug: {
    labelKey: "sidebar.debug",
    icon: FlaskIcon,
    component: DebugSettings,
    enabled: (settings) => settings?.debug_mode ?? false,
  },
  about: {
    labelKey: "sidebar.about",
    icon: InfoIcon,
    component: AboutSettings,
    enabled: () => true,
  },
} as const satisfies Record<string, SectionConfig>;

export type SidebarSection = keyof typeof SECTIONS_CONFIG;

const SECTION_ORDER: readonly SidebarSection[] = [
  "general",
  "transcription",
  "history",
  "meetings",
  "insights",
  "advanced",
  "debug",
  "about",
];

interface SidebarProps {
  activeSection: SidebarSection;
  onSectionChange: (section: SidebarSection) => void;
}

const SIDEBAR_WIDTH = 160;

/** A section's icon: outlined at rest, filled when its page is open. */
const navIcon = (Icon: Icon, weight: "regular" | "fill") => (
  <Icon size={20} weight={weight} aria-hidden="true" />
);

export const Sidebar: React.FC<SidebarProps> = ({
  activeSection,
  onSectionChange,
}) => {
  const { t } = useTranslation();
  const availableSections = useSettingsValue((settings) =>
    SECTION_ORDER.filter((sectionId) =>
      SECTIONS_CONFIG[sectionId].enabled(settings),
    ),
  );

  return (
    <SideNav
      aria-label={t("tray.settings")}
      // Narrower than Astryx's 260 px default: the window can be 680 px
      // wide, and the page beside it needs room for its control rail.
      style={{ width: SIDEBAR_WIDTH }}
      className="settings-sidebar shrink-0 border-e border-[var(--settings-divider)]"
      header={
        <MurmurTextLogo width={120} className="mx-auto mt-4 mb-3 shrink-0" />
      }
      footer={
        <SideNavItem
          label={t("sidebar.star")}
          icon={navIcon(StarIcon, "regular")}
          onClick={openProjectPage}
        />
      }
    >
      {/* Safari 14.0 only honors the gap between these rows in grid, not flex. */}
      <div className="grid grid-cols-1 gap-1">
        {availableSections.map((sectionId) => {
          const section = SECTIONS_CONFIG[sectionId];
          return (
            <SideNavItem
              key={sectionId}
              label={t(section.labelKey)}
              icon={navIcon(section.icon, "regular")}
              selectedIcon={navIcon(section.icon, "fill")}
              isSelected={activeSection === sectionId}
              onClick={() => onSectionChange(sectionId)}
            />
          );
        })}
      </div>
    </SideNav>
  );
};
