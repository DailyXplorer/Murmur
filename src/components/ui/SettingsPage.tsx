import type { ReactNode } from "react";

interface SettingsPageProps {
  label: string;
  children: ReactNode;
}

export const SettingsPage = ({ label, children }: SettingsPageProps) => (
  <main aria-label={label} className="mx-auto w-full max-w-3xl space-y-6 pb-2">
    <h1 className="font-title text-[22px] leading-tight font-semibold tracking-tight text-[var(--settings-heading)]">
      {label}
    </h1>
    {children}
  </main>
);
