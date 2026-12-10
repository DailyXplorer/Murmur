import React from "react";
import { InSettingsRow } from "./rowContext";

interface SettingsGroupProps {
  title: string;
  action?: React.ReactNode;
  children: React.ReactNode;
}

export const SettingsGroup: React.FC<SettingsGroupProps> = ({
  title,
  action,
  children,
}) => {
  return (
    <section className="space-y-2">
      <div className="flex min-h-7 items-center justify-between gap-4 px-1">
        {/* Astryx heading 4: Libre Franklin, semibold. */}
        <h2 className="min-w-0 text-balance font-title text-[length:var(--text-heading-4-size)] leading-[var(--text-heading-4-leading)] font-semibold text-[var(--color-text-primary)]">
          {title}
        </h2>
        {/* A section's action (Open folder) is a side action like a row's:
            the quiet button. */}
        {action && (
          <div className="shrink-0">
            <InSettingsRow.Provider value={true}>
              {action}
            </InSettingsRow.Provider>
          </div>
        )}
      </div>
      {/* An Astryx card: surface, hairline border, container radius. Not the
          Card component, whose padding and overflow clipping would cut the
          rows' dropdowns and bubbles. */}
      <div className="overflow-visible rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-card)]">
        <div className="divide-y divide-[var(--color-border)]">{children}</div>
      </div>
    </section>
  );
};
