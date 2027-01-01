import {
  startTransition,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { toast, Toaster } from "sonner";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import {
  checkAccessibilityPermission,
  checkMicrophonePermission,
} from "tauri-plugin-macos-permissions-api";
import { RecordingErrorEvent } from "./lib/types/events";
import "./App.css";
import AccessibilityPermissions from "./components/AccessibilityPermissions";
import Footer from "./components/footer";
import {
  AccessibilityOnboarding,
  DoneOnboarding,
  LocalModelOnboarding,
  ProviderOnboarding,
  StyleOnboarding,
} from "./components/onboarding";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { MurmurTheme } from "./components/theme/MurmurTheme";
import { Sidebar, SidebarSection, SECTIONS_CONFIG } from "./components/Sidebar";
import { WhatsNewGate } from "./components/whats-new";
import { useSettingsValue } from "./hooks/useSettings";
import { useSettingsStore } from "./stores/settingsStore";
import {
  commands,
  events,
  type DictationStyle,
  type Engine,
  type LocalModelStatus,
} from "@/bindings";
import { isWindows } from "@/lib/platform";
import { LocalSttCard } from "./components/LocalSttCard";
import { LocalModelPill } from "./components/LocalModelPill";
import type { MeetingOpenRequest } from "./components/meetings/MeetingsPage";

/** A new install goes model → permissions → account → style (when AI
 * cleanup can run) → finish (on this Mac only) → done. `returning`: setup
 * was finished before, and a permission went missing since; granting it
 * again leads back to the app. `engine` is the one chosen in the model
 * step; the cloud makes the account required. `cloudAccount`: the cloud
 * chosen at the finish step without an account; the engine changes once
 * signed in, and Back leads to the finish step again. */
type OnboardingState =
  | { kind: "model"; status: LocalModelStatus }
  | { kind: "permissions"; returning: true }
  | { kind: "permissions"; returning: false; engine: Engine }
  | { kind: "account"; engine: Engine }
  | { kind: "cloudAccount" }
  | { kind: "style"; next: "finish" | "done" }
  | { kind: "finish" }
  | { kind: "done" };

/** A style only changes what AI cleanup writes, so the step shows only when
 * cleanup is on and has an account to run with. */
const stepAfterAccount = (
  engine: Engine | undefined,
  cleanupCanRun: boolean,
): OnboardingState => {
  const next = engine === "local" ? "finish" : "done";
  return cleanupCanRun ? { kind: "style", next } : { kind: next };
};

/** Mirrors `FailureKind` in src-tauri/src/transcription_error.rs. */
type FailureKind =
  | "network"
  | "timeout"
  | "rate_limited"
  | "server_error"
  | "connection_dropped"
  | "session_expired"
  | "signed_out"
  | "too_large"
  | "rejected"
  | "local_not_ready"
  | "local_failed"
  | "language_needs_cloud"
  | "other";

interface TranscriptionErrorEvent {
  kind: FailureKind;
  detail: string;
}

/** The same messages the overlay and notifications show. */
const FAILURE_MESSAGE_KEYS: Record<FailureKind, string> = {
  network: "tray.errorNetwork",
  timeout: "tray.errorTimeout",
  rate_limited: "tray.errorRateLimited",
  server_error: "tray.errorServer",
  connection_dropped: "tray.errorServer",
  session_expired: "tray.errorSessionExpired",
  signed_out: "tray.errorSignedOut",
  too_large: "tray.errorTooLarge",
  rejected: "tray.errorTranscription",
  local_not_ready: "tray.errorLocalNotReady",
  local_failed: "tray.errorLocalFailed",
  language_needs_cloud: "tray.errorLanguageNeedsCloud",
  other: "tray.errorTranscription",
};

const initializeKeyboardAutomation = async () => {
  const [enigoResult, shortcutsResult] = await Promise.all([
    commands.initializeEnigo(),
    commands.initializeShortcuts(),
  ]);

  if (enigoResult.status === "error") {
    throw new Error(enigoResult.error);
  }
  if (shortcutsResult.status === "error") {
    throw new Error(shortcutsResult.error);
  }
};

/** Windows asks for no Accessibility permission, only the microphone. */
const hasRequiredPermissions = async (): Promise<boolean> => {
  if (isWindows) {
    const result = await commands.getMicrophoneAuthorizationStatus();
    if (result.status === "error") throw new Error(result.error);
    return result.data === 3;
  }
  const [hasAccessibility, hasMicrophone] = await Promise.all([
    checkAccessibilityPermission(),
    checkMicrophonePermission(),
  ]);
  return hasAccessibility && hasMicrophone;
};

const revealMainWindowForPermissions = async () => {
  try {
    await commands.showMainWindowCommand();
  } catch (e) {
    console.warn("Failed to show main window for permission onboarding:", e);
  }
};

const isSidebarSection = (value: string): value is SidebarSection =>
  value in SECTIONS_CONFIG;

const renderSettingsContent = (
  section: SidebarSection,
  meetingOpenRequest: MeetingOpenRequest | null,
) => {
  const ActiveComponent = SECTIONS_CONFIG[section].component;
  const MeetingsComponent = SECTIONS_CONFIG.meetings.component;
  return (
    <Suspense fallback={null}>
      {section === "meetings" ? (
        <MeetingsComponent openRequest={meetingOpenRequest} />
      ) : (
        <ActiveComponent />
      )}
    </Suspense>
  );
};

/** Settings window shell, including first-run onboarding. */
function App() {
  const { t } = useTranslation();
  const [onboardingState, setOnboardingState] =
    useState<OnboardingState | null>(null);
  const [currentSection, setCurrentSection] =
    useState<SidebarSection>("general");
  const settingsScroll = useRef<HTMLDivElement>(null);
  // The pages share a scroller. Reset it only when the new page commits,
  // so the old one stays in place while a lazy section loads.
  useLayoutEffect(() => {
    if (settingsScroll.current) settingsScroll.current.scrollTop = 0;
  }, [currentSection]);
  const [meetingOpenRequest, setMeetingOpenRequest] =
    useState<MeetingOpenRequest | null>(null);
  const selectSection = (section: SidebarSection) => {
    const show = () => {
      setMeetingOpenRequest(null);
      setCurrentSection(section);
    };
    // Keep the previous page visible while a lazy section loads. The
    // other sections are already in memory and can switch immediately.
    if (
      section === "history" ||
      section === "meetings" ||
      section === "insights"
    ) {
      startTransition(show);
    } else {
      show();
    }
  };
  // Only what the shell reads: the open page renders by itself.
  const settings = useSettingsValue((current) => ({
    debug_mode: current?.debug_mode ?? false,
    dictation_style: current?.dictation_style ?? "normal",
    usesLocalEngine: current?.transcription_engine === "local",
  }));
  const updateSetting = useSettingsStore((state) => state.updateSetting);
  const refreshSettings = useSettingsStore((state) => state.refreshSettings);
  const refreshAudioDevices = useSettingsStore(
    (state) => state.refreshAudioDevices,
  );
  const refreshOutputDevices = useSettingsStore(
    (state) => state.refreshOutputDevices,
  );
  const hasCompletedPostOnboardingInit = useRef(false);

  useEffect(() => {
    checkOnboardingStatus();
  }, []);

  // The finish step tells the user to hold the shortcut, so it must work.
  useEffect(() => {
    if (
      (onboardingState?.kind !== "done" &&
        onboardingState?.kind !== "finish") ||
      hasCompletedPostOnboardingInit.current
    ) {
      return;
    }

    let cancelled = false;

    const initializeAfterOnboarding = async () => {
      try {
        await initializeKeyboardAutomation();
        if (cancelled) {
          return;
        }
        hasCompletedPostOnboardingInit.current = true;
        refreshAudioDevices();
        refreshOutputDevices();
      } catch (e) {
        console.warn("Failed to initialize:", e);
        if (cancelled) {
          return;
        }
        await revealMainWindowForPermissions();
        setOnboardingState({ kind: "permissions", returning: true });
      }
    };

    void initializeAfterOnboarding();

    return () => {
      cancelled = true;
    };
  }, [onboardingState, refreshAudioDevices, refreshOutputDevices]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      const isDebugShortcut =
        event.shiftKey &&
        event.key.toLowerCase() === "d" &&
        (event.ctrlKey || event.metaKey);

      if (isDebugShortcut) {
        event.preventDefault();
        updateSetting("debug_mode", !settings.debug_mode);
      }
    };

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [settings.debug_mode, updateSetting]);

  useEffect(() => {
    const unlisten = listen<RecordingErrorEvent>("recording-error", (event) => {
      const { error_type, detail } = event.payload;

      if (error_type === "microphone_permission_denied") {
        toast.error(t("errors.micPermissionDeniedTitle"), {
          description: t(
            isWindows
              ? "errors.micPermissionDenied.windows"
              : "errors.micPermissionDenied.macos",
          ),
        });
      } else if (error_type === "no_input_device") {
        toast.error(t("errors.noInputDeviceTitle"), {
          description: t("errors.noInputDevice"),
        });
      } else {
        toast.error(
          t("errors.recordingFailed", { error: detail ?? "Unknown error" }),
        );
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  useEffect(() => {
    const unlisten = listen("paste-error", () => {
      toast.error(t("errors.pasteFailedTitle"), {
        description: t("errors.pasteFailed"),
      });
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  useEffect(() => {
    const unlisten = listen<TranscriptionErrorEvent>(
      "transcription-error",
      (event) => {
        toast.error(t("errors.transcriptionFailedTitle"), {
          description: t(FAILURE_MESSAGE_KEYS[event.payload.kind]),
          action: {
            label: t("transcriptionFailedAction"),
            onClick: () => setCurrentSection("transcription"),
          },
        });
      },
    );
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  // Rust closes this window when it is hidden and nothing needs it, and
  // reopens the section the user left.
  const settingsView = onboardingState?.kind;
  useEffect(() => {
    if (settingsView === undefined) return;
    void commands
      .reportSettingsView(
        settingsView === "done"
          ? { section: currentSection }
          : settingsView === "finish"
            ? "practice"
            : "onboarding",
      )
      .catch((error: unknown) => {
        console.warn("Failed to report the settings view:", error);
      });
  }, [settingsView, currentSection]);

  const settingsShown = onboardingState?.kind === "done";
  useEffect(() => {
    if (!settingsShown) return;
    let disposed = false;
    const takeOpen = async () => {
      if (disposed) return;
      try {
        const target = await commands.takeMeetingsAction();
        if (disposed || target === null) return;
        startTransition(() => {
          setMeetingOpenRequest({ target });
          setCurrentSection("meetings");
        });
      } catch (error) {
        console.warn("Failed to read the meeting navigation action:", error);
      }
    };
    const unlisten = listen("open-meetings", () => void takeOpen());
    void unlisten.then(takeOpen).catch((error: unknown) => {
      console.warn("Failed to listen for meeting navigation:", error);
    });
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, [settingsShown]);

  // A switch made while this window was closed is told once it opens: the
  // toaster renders from then on.
  const toasterShown = onboardingState !== null;
  useEffect(() => {
    if (!toasterShown) return;
    const announce = async () => {
      if (!(await commands.takeMainAction("switched_to_local"))) return;
      toast.success(t("localSttCard.switched"), {
        description: t("localSttCard.switchedDescription", {
          section: t("sidebar.transcription"),
        }),
      });
    };
    const unlisten = events.switchedToLocal.listen(() => void announce());
    void unlisten.then(announce).catch((error: unknown) => {
      console.warn("Failed to read the switch to the local engine:", error);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t, toasterShown]);

  const checkOnboardingStatus = async () => {
    try {
      const settingsResult = await commands.getAppSettings();
      const hasCompletedOnboarding =
        settingsResult.status === "ok" &&
        settingsResult.data.onboarding_completed === true;
      if (hasCompletedOnboarding) {
        try {
          if (!(await hasRequiredPermissions())) {
            await revealMainWindowForPermissions();
            setOnboardingState({ kind: "permissions", returning: true });
            return;
          }
        } catch (e) {
          console.warn("Failed to check macOS permissions:", e);
        }

        try {
          await initializeKeyboardAutomation();
        } catch (e) {
          console.warn("Failed to initialize:", e);
          await revealMainWindowForPermissions();
          setOnboardingState({ kind: "permissions", returning: true });
          return;
        }

        hasCompletedPostOnboardingInit.current = true;
        refreshAudioDevices();
        refreshOutputDevices();
        const lastSection = await commands
          .getLastSettingsSection()
          .catch(() => null);
        if (
          lastSection &&
          isSidebarSection(lastSection) &&
          SECTIONS_CONFIG[lastSection].enabled(settingsResult.data)
        ) {
          setCurrentSection(lastSection);
        }
        setOnboardingState({ kind: "done" });
        return;
      }
    } catch (error) {
      console.error("Failed to check onboarding status:", error);
    }
    await startNewInstall();
  };

  /** Offers the local model first, unless this Mac cannot run it. */
  const startNewInstall = async () => {
    try {
      const result = await commands.getLocalModelStatus();
      if (result.status === "ok" && result.data.state.state !== "unsupported") {
        setOnboardingState({ kind: "model", status: result.data });
        return;
      }
    } catch (error) {
      console.warn("Failed to read the local model status:", error);
    }
    await saveEngine("cloud");
    setOnboardingState({
      kind: "permissions",
      returning: false,
      engine: "cloud",
    });
  };

  /** Picking this Mac also starts the model's download. */
  const saveEngine = async (engine: Engine): Promise<boolean> => {
    try {
      const result = await commands.changeTranscriptionEngineSetting(engine);
      if (result.status === "error") {
        console.warn("Failed to save the engine:", result.error);
        return false;
      }
      await refreshSettings();
      return true;
    } catch (error) {
      console.warn("Failed to save the engine:", error);
      return false;
    }
  };

  const handleModelChoice = async (engine: Engine) => {
    if (!(await saveEngine(engine))) {
      toast.error(t("settings.transcription.engine.error"));
      return;
    }
    setOnboardingState({ kind: "permissions", returning: false, engine });
  };

  const handlePermissionsComplete = useCallback(() => {
    setOnboardingState((current) => {
      if (current?.kind !== "permissions") return current;
      return current.returning
        ? { kind: "done" }
        : { kind: "account", engine: current.engine };
    });
  }, []);

  const handleProviderComplete = async (
    connected: boolean,
  ): Promise<boolean> => {
    try {
      const result = await commands.completeOnboarding();
      if (result.status === "error") {
        console.warn("Failed to complete onboarding:", result.error);
        toast.error(t("onboarding.provider.completionFailed"));
        return false;
      }
      await refreshSettings();
    } catch (e) {
      console.warn("Failed to complete onboarding:", e);
      toast.error(t("onboarding.provider.completionFailed"));
      return false;
    }
    // Onboarding keeps the cloud on a Mac that cannot run the local model.
    const saved = useSettingsStore.getState().settings;
    setOnboardingState(
      stepAfterAccount(
        saved?.transcription_engine,
        connected && (saved?.ai_cleanup_enabled ?? true),
      ),
    );
    return true;
  };

  const leaveStyleStep = () =>
    setOnboardingState((current) =>
      current?.kind === "style" ? { kind: current.next } : current,
    );

  const handleStyleChoice = async (style: DictationStyle): Promise<boolean> => {
    if (!(await updateSetting("dictation_style", style))) {
      toast.error(t("settings.transcription.style.error"));
      return false;
    }
    leaveStyleStep();
    return true;
  };

  const switchToCloud = async (): Promise<boolean> => {
    if (!(await saveEngine("cloud"))) {
      toast.error(t("settings.transcription.engine.error"));
      return false;
    }
    setOnboardingState({ kind: "done" });
    return true;
  };

  /** From the finish step, after the download stopped. Without an account
   * the engine stays on this Mac until the user signs in. */
  const handleUseCloud = async () => {
    const auth = await commands.getCodexAuthStatus().catch(() => null);
    if (auth?.signed_in) {
      await switchToCloud();
    } else {
      setOnboardingState({ kind: "cloudAccount" });
    }
  };

  const toaster = (
    <Toaster
      theme="system"
      toastOptions={{
        unstyled: true,
        classNames: {
          // Sonner sets a system font on its container even in unstyled
          // mode. Set the theme fonts on the toast and its heading.
          toast:
            "ax-popover flex items-center gap-3 px-4 py-3 font-sans text-sm",
          title: "font-title font-semibold text-[var(--color-text-primary)]",
          description: "text-[var(--color-text-secondary)]",
          actionButton:
            "h-7 cursor-pointer whitespace-nowrap rounded-[var(--radius-element)] bg-[var(--color-accent)] px-2.5 text-xs font-medium text-[var(--color-on-accent)] hover:bg-[var(--color-background-ui-hover)]",
        },
      }}
    />
  );

  if (onboardingState === null) {
    return null;
  }

  // While the user grants permissions and connects ChatGPT, the model
  // downloads; this says how far it got.
  const downloadingPill = settings.usesLocalEngine && (
    <LocalModelPill className="pointer-events-none fixed top-3 end-3 z-10" />
  );

  let content: ReactNode;
  if (onboardingState.kind === "model") {
    content = (
      <LocalModelOnboarding
        status={onboardingState.status}
        onChoose={handleModelChoice}
      />
    );
  } else if (onboardingState.kind === "permissions") {
    content = (
      <>
        {!onboardingState.returning && downloadingPill}
        <AccessibilityOnboarding onComplete={handlePermissionsComplete} />
      </>
    );
  } else if (onboardingState.kind === "account") {
    content = (
      <>
        {downloadingPill}
        <ProviderOnboarding
          onComplete={handleProviderComplete}
          optional={onboardingState.engine === "local"}
        />
      </>
    );
  } else if (onboardingState.kind === "cloudAccount") {
    content = (
      <ProviderOnboarding
        onComplete={switchToCloud}
        optional={false}
        onBack={() => setOnboardingState({ kind: "finish" })}
      />
    );
  } else if (onboardingState.kind === "style") {
    content = (
      <>
        {downloadingPill}
        <StyleOnboarding
          stored={settings.dictation_style}
          onContinue={handleStyleChoice}
          onSkip={leaveStyleStep}
        />
      </>
    );
  } else if (onboardingState.kind === "finish") {
    content = (
      <DoneOnboarding
        onFinish={() => setOnboardingState({ kind: "done" })}
        onUseCloud={handleUseCloud}
      />
    );
  } else {
    content = (
      <div className="h-screen flex flex-col select-none cursor-default">
        <ErrorBoundary context="What's New">
          <WhatsNewGate />
        </ErrorBoundary>
        <div className="flex-1 flex overflow-hidden">
          <Sidebar
            activeSection={currentSection}
            onSectionChange={selectSection}
          />
          <div className="flex-1 flex flex-col overflow-hidden bg-[var(--settings-surface)]">
            <div
              ref={settingsScroll}
              data-settings-scroll
              className="relative flex-1 overflow-y-auto"
            >
              <div className="flex flex-col items-center gap-4 px-[26px] py-[22px]">
                {settings.usesLocalEngine && (
                  <LocalModelPill className="flex w-full max-w-3xl justify-end" />
                )}
                {!isWindows && <AccessibilityPermissions />}
                {(currentSection === "general" ||
                  currentSection === "transcription") && <LocalSttCard />}
                {renderSettingsContent(currentSection, meetingOpenRequest)}
              </div>
            </div>
            {/* The version and update status close the page column, so the
                sidebar runs the full height as an Astryx SideNav does. */}
            <Footer />
          </div>
        </div>
      </div>
    );
  }

  // The theme sits in App rather than at the mount point so the test pages
  // that render App alone get the same palette and type.
  return (
    <MurmurTheme>
      {toaster}
      {content}
    </MurmurTheme>
  );
}

export default App;
