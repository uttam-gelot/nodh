import type { ReactNode } from "react";

type TableShellProps = {
  caption: string;
  children: ReactNode;
};

export function TableShell({ caption, children }: TableShellProps) {
  return (
    <div className="table-shell" role="region" aria-label={caption} tabIndex={0}>
      <table>
        <caption>{caption}</caption>
        {children}
      </table>
    </div>
  );
}
