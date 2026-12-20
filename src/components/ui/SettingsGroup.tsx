import React from "react";
import { InSettingsRow } from "./rowContext";

interface SettingsGroupProps {
  title?: string;
  action?: React.ReactNode;
  children: React.ReactNode;
}

export const SettingsGroup: React.FC<SettingsGroupProps> = ({
  title,
  action,
  children,
}) => (
  <section className="space-y-1">
    {title && (
      <div className="flex min-h-7 items-center justify-between gap-4">
        <h2 className="min-w-0 text-balance font-title text-base font-semibold text-[var(--settings-heading)]">
          {title}
        </h2>
        {action && (
          <div className="shrink-0">
            <InSettingsRow.Provider value={true}>
              {action}
            </InSettingsRow.Provider>
          </div>
        )}
      </div>
    )}
    <div className="divide-y divide-[var(--settings-divider)]">{children}</div>
  </section>
);
