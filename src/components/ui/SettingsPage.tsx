import React, { useLayoutEffect, useRef } from "react";
import { useTranslation } from "react-i18next";

interface SettingsPageProps {
  label: string;
  children: React.ReactNode;
  preferences?: React.ReactNode;
  listLoading?: boolean;
  onPreferencesJump?: () => void;
}

export const SettingsPage: React.FC<SettingsPageProps> = ({
  label,
  children,
  preferences,
  listLoading = false,
  onPreferencesJump,
}) => {
  const { t } = useTranslation();
  const target = useRef<HTMLDivElement>(null);
  const pendingJump = useRef(false);

  // The first page can replace a short loading message after the jump.
  // Keep the destination visible once, without stealing focus back.
  useLayoutEffect(() => {
    if (listLoading || !pendingJump.current) return;
    pendingJump.current = false;
    const focused = document.activeElement;
    if (!focused || !target.current?.contains(focused)) return;
    onPreferencesJump?.();
    focused.scrollIntoView({
      block: focused === target.current ? "start" : "nearest",
    });
  }, [listLoading, onPreferencesJump]);

  return (
    <main
      aria-label={label}
      className="mx-auto w-full max-w-3xl space-y-6 pb-2"
    >
      <header className="flex items-center justify-between gap-4">
        <h1 className="font-title text-[22px] leading-tight font-semibold tracking-tight text-[var(--settings-heading)]">
          {label}
        </h1>
        {preferences && (
          <button
            type="button"
            className="cursor-pointer rounded-sm text-sm font-medium text-accent-text hover:underline focus-visible:outline-2 focus-visible:outline-accent-text"
            onClick={() => {
              pendingJump.current = listLoading;
              onPreferencesJump?.();
              // Move keyboard navigation with the viewport, past the whole list.
              target.current?.focus({ preventScroll: true });
              target.current?.scrollIntoView({ block: "start" });
            }}
          >
            {t("settings.preferences")}
          </button>
        )}
      </header>
      {children}
      {preferences && (
        <div
          ref={target}
          tabIndex={-1}
          className="scroll-mt-5 space-y-6 outline-none"
        >
          {preferences}
        </div>
      )}
    </main>
  );
};
