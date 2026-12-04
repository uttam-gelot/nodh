import { useId, type ReactNode } from "react";

import { cn } from "@/lib/utils";

type PageHeaderProps = {
  eyebrow?: string;
  title: string;
  description?: string;
  flowContext?: string;
  action?: ReactNode;
  /**
   * Tabs for the page. They sit at the bottom of the header, so they stay at the top
   * of the window with it while the page scrolls.
   */
  nav?: ReactNode;
};

/** Shared title block for work screens so actions and context align consistently. */
export function PageHeader({
  eyebrow,
  title,
  description,
  flowContext,
  action,
  nav,
}: PageHeaderProps) {
  return (
    <header className={cn("page-header", nav && "page-header--with-nav")} data-tauri-drag-region>
      <div className="page-header__copy" data-tauri-drag-region>
        {eyebrow && <p className="eyebrow">{eyebrow}</p>}
        <h1>{title}</h1>
        {flowContext && <p className="page-header__context">Flow: {flowContext}</p>}
        {description && <p className="page-header__description">{description}</p>}
      </div>
      {action && <div className="page-header__action">{action}</div>}
      {nav && <div className="page-header__nav">{nav}</div>}
    </header>
  );
}

type InspectorLayoutProps = {
  children: ReactNode;
  inspector?: ReactNode;
  className?: string;
};

/** Provides a stable main-plus-inspector frame for detail screens. */
export function InspectorLayout({ children, inspector, className }: InspectorLayoutProps) {
  return (
    <div className={cn("inspector-layout", inspector && "inspector-layout--open", className)}>
      <div className="inspector-layout__main">{children}</div>
      {inspector && (
        <aside className="inspector-layout__inspector" aria-label="Details">
          {inspector}
        </aside>
      )}
    </div>
  );
}

type PlaceholderPageProps = {
  title: string;
  description: string;
};

export function PlaceholderPage({ title, description }: PlaceholderPageProps) {
  const headingId = useId();

  return (
    <main className="page" id="main-content">
      <PageHeader eyebrow="Workspace" title={title} description={description} />
      <InspectorLayout>
        <section className="page-placeholder" aria-labelledby={headingId}>
          <p className="eyebrow">Coming next</p>
          <h2 id={headingId}>This workspace is ready for setup.</h2>
          <p>The navigation is in place. The {title.toLowerCase()} workflow will be added next.</p>
        </section>
      </InspectorLayout>
    </main>
  );
}
