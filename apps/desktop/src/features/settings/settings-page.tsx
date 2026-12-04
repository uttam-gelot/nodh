import { useState, type ReactNode } from "react";
import { Link, useLocation } from "react-router-dom";

import { PageHeader } from "@/app/page-shell";
import {
  useAppBootstrap,
  useGlobalAdvancedBackupOverrides,
  useGlobalExcludes,
  useGlobalPruneDays,
  useLocations,
  useSetAdvancedBackupSetting,
  useSetGlobalExcludes,
  useSetPruneDays,
  useUnsetAdvancedBackupSetting,
  useUnsetPruneDays,
} from "@/app/queries";
import type { AdvancedBackupKey } from "@/app/api";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PatternListEditor } from "@/features/excludes/pattern-list-editor";
import { ChoiceSetting, NumberSetting, formatDays } from "@/features/settings/inheritable-setting";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  WRITERS_HINT,
  advancedChoices,
  WRITERS_DEFAULT_TEXT,
  WRITERS_LABEL,
  formatWriters,
} from "@/lib/advanced-backup-options";
import { AiAssistantsSettings } from "@/features/settings/ai-assistants";
import { CommandLineToolSetting } from "@/features/settings/command-line-tool";
import {
  DefaultScheduleSetting,
  ScheduledBackupsSetting,
} from "@/features/settings/scheduled-backups";
import { ThemePicker } from "@/features/settings/theme-picker";
import type { LocationSummary } from "@/schemas/app-bootstrap";
import { getUserFacingMessage } from "@/lib/errors";

type SettingsTab = "general" | "backups" | "s3-credentials" | "advanced";

/** A row that is not inherited: a label and hint on the left, a control on the right. */
function PlainSettingRow({
  label,
  hint,
  children,
}: {
  label: string;
  hint: string;
  children: ReactNode;
}) {
  return (
    <div className="setting-row">
      <dt>{label}</dt>
      <dd className="setting-row__info">
        <div className="setting-row__hint">{hint}</div>
      </dd>
      <dd className="setting-row__control">{children}</dd>
    </div>
  );
}

function GeneralTab() {
  const bootstrap = useAppBootstrap();
  const version = bootstrap.isSuccess
    ? `nodh ${bootstrap.data.app_version}`
    : bootstrap.isError
      ? "Unknown"
      : "Loading…";

  return (
    <section className="flow-detail-section" aria-labelledby="settings-general-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="settings-general-heading">General</h2>
          <p>How nodh looks, and which version runs.</p>
        </div>
      </div>
      <dl className="flow-detail-settings__list">
        <PlainSettingRow
          label="Theme"
          hint="Match system follows the system appearance and changes with it."
        >
          <ThemePicker />
        </PlainSettingRow>
        <PlainSettingRow label="Version" hint="The version of this app and its backup engine.">
          <span className="setting-row__static">{version}</span>
        </PlainSettingRow>
      </dl>
    </section>
  );
}

function AdvancedTab() {
  return (
    <>
      <section className="flow-detail-section" aria-labelledby="settings-cli-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="settings-cli-heading">Command line</h2>
            <p>Run nodh from a terminal or a script. AI tools need it too.</p>
          </div>
        </div>
        <dl className="flow-detail-settings__list">
          <CommandLineToolSetting />
        </dl>
      </section>
      <section className="flow-detail-section" aria-labelledby="settings-ai-heading">
        <div className="flow-detail-section__header">
          <div>
            <h2 id="settings-ai-heading">AI assistants</h2>
            <p>
              Let an AI tool check your backups, find files, and start a backup. It cannot delete or
              overwrite files.
            </p>
          </div>
        </div>
        <dl className="flow-detail-settings__list">
          <AiAssistantsSettings />
        </dl>
      </section>
    </>
  );
}

const GLOBAL_RESET = "no global default";

/** At global scope the stored value is also the value runs use. */
function formatted(own: number | null, format: (value: number) => string) {
  const text = own === null ? null : format(own);
  return { own: text, effective: text };
}

/**
 * The global `prune_days` default: applies to every Flow and Location unless
 * overridden closer to it.
 */
function GlobalPruneDaysControl() {
  const days = useGlobalPruneDays();
  const setDays = useSetPruneDays();
  const unsetDays = useUnsetPruneDays();
  const own = days.data ?? null;

  return (
    <NumberSetting
      label="Clean up old deleted files"
      value={formatted(own, formatDays)}
      initial={own}
      unsetText="Not set. Clean Up Old Deleted Files asks for a number of days each time."
      min={1}
      max={3650}
      unit="days"
      resetTo={GLOBAL_RESET}
      isPending={setDays.isPending || unsetDays.isPending}
      onSave={(value) => setDays.mutateAsync({ scope: "global", id: null, days: value })}
      onReset={() => unsetDays.mutateAsync({ scope: "global", id: null })}
      hint="How long nodh keeps the backup of a file you deleted. Longer gives you more time to get back a file you deleted by mistake. Shorter frees space on the drive sooner. A Location or Flow can set its own value."
    />
  );
}

/**
 * The global defaults for the four advanced backup flags. A missing value means the
 * engine picks one, so the first segment reads "Default" rather than "Inherit".
 */
function GlobalAdvancedBackupControls() {
  const overrides = useGlobalAdvancedBackupOverrides();
  const setSetting = useSetAdvancedBackupSetting();
  const unsetSetting = useUnsetAdvancedBackupSetting();
  const isPending = setSetting.isPending || unsetSetting.isPending;
  const writers = overrides.data?.writers ? Number(overrides.data.writers) : null;

  const set = (key: AdvancedBackupKey, value: string) =>
    setSetting.mutateAsync({ scope: "global", id: null, key, value });
  const unset = (key: AdvancedBackupKey) =>
    unsetSetting.mutateAsync({ scope: "global", id: null, key });

  return (
    <>
      <NumberSetting
        label={WRITERS_LABEL}
        value={formatted(writers, formatWriters)}
        initial={writers}
        unsetText={WRITERS_DEFAULT_TEXT}
        min={1}
        max={64}
        unit="at once"
        resetTo="the default"
        isPending={isPending}
        onSave={(value) => set("writers", String(value))}
        onReset={() => unset("writers")}
        hint={WRITERS_HINT}
      />
      {advancedChoices().map((choice) => {
        const own = overrides.data?.[choice.key] ?? null;
        return (
          <ChoiceSetting
            key={choice.key}
            label={choice.label}
            value={{ own, effective: own }}
            options={choice.options}
            unsetText={choice.defaultText}
            inheritLabel="Default"
            isPending={isPending}
            onSelect={(value) => set(choice.key, value)}
            onReset={() => unset(choice.key)}
            hint={choice.hint}
          />
        );
      })}
    </>
  );
}

/**
 * The first thing on the Backups tab: these values are defaults, and a Location or a
 * Flow can change them. Without it, a user who changed a Flow wonders why this page
 * shows a different value.
 */
function ScopeNote() {
  return (
    <div className="settings-scope-note" role="note">
      <strong>These settings are the defaults for every Flow.</strong>
      <p>
        A Location or a Flow can change any of them for itself. A backup uses the Flow&apos;s own
        value first, then its Location&apos;s value, then the value here.
      </p>
      <p>
        Change a Location on the <Link to="/locations">Locations</Link> page. Change a Flow on its{" "}
        <Link to="/flows">Settings tab</Link>.
      </p>
    </div>
  );
}

function BackupsTab() {
  return (
    <section className="flow-detail-section" aria-labelledby="settings-backups-heading">
      <h2 id="settings-backups-heading" className="sr-only">
        Backup defaults
      </h2>
      <ScopeNote />
      <dl className="flow-detail-settings__list">
        <ScheduledBackupsSetting />
        <DefaultScheduleSetting />
        <GlobalPruneDaysControl />
        <GlobalAdvancedBackupControls />
      </dl>
      <GlobalExclusions />
    </section>
  );
}

/**
 * The global exclude list. Every backup run skips these paths, then also skips the
 * Flow's own patterns. Each add or remove saves at once, so there is no Save button to
 * forget. Removing the last pattern clears the setting.
 */
function GlobalExclusions() {
  const excludes = useGlobalExcludes();
  const save = useSetGlobalExcludes();
  const saved = excludes.data ?? [];
  const store = (patterns: string[]) =>
    save.mutateAsync(patterns).then(
      () => true,
      () => false,
    );

  return (
    <div className="settings-exclusions" aria-labelledby="settings-exclusions-heading" role="group">
      <h3 id="settings-exclusions-heading">Files and folders to skip</h3>
      <p className="settings-exclusions__text">
        nodh does not back up a file or folder that matches a rule here. Use it for things you never
        need back, such as caches, build output or log files. A Flow can add rules of its own, and a
        Location or a Flow can turn off a rule from this list.
      </p>
      {excludes.isError ? (
        <p className="form-field__error" role="alert">
          {getUserFacingMessage(excludes.error)}
        </p>
      ) : (
        <>
          <PatternListEditor
            id="global-exclude"
            title="Rules"
            description={
              <>
                Type a name to skip it in every folder, for example <code>*.log</code> or{" "}
                <code>node_modules</code>. Type a path with a slash to skip only that path, counted
                from the top of the source folder, for example <code>build/**</code>.
              </>
            }
            patterns={saved}
            emptyText="No rules yet. nodh backs up every file, except what a Flow skips itself."
            disabled={excludes.isPending || save.isPending}
            onAdd={(pattern) => store([...saved, pattern])}
            onRemove={(pattern) => void store(saved.filter((item) => item !== pattern))}
          />
          {save.isError ? (
            <p className="form-field__error" role="alert">
              {getUserFacingMessage(save.error)}
            </p>
          ) : null}
        </>
      )}
    </div>
  );
}

type CredentialPrefixGroup = {
  prefix: string;
  locationNames: string[];
};

function groupS3CredentialPrefixes(
  locations: LocationSummary[] | undefined,
): CredentialPrefixGroup[] {
  const locationNamesByPrefix = new Map<string, string[]>();
  for (const location of locations ?? []) {
    if (location.kind !== "s3" || !location.credential_env) continue;
    const locationNames = locationNamesByPrefix.get(location.credential_env) ?? [];
    locationNames.push(location.name);
    locationNamesByPrefix.set(location.credential_env, locationNames);
  }
  return [...locationNamesByPrefix.entries()]
    .map(([prefix, locationNames]) => ({ prefix, locationNames }))
    .sort((a, b) => a.prefix.localeCompare(b.prefix));
}

/**
 * Read-only view of the S3 credential environment prefixes already in use, derived from
 * existing S3 Locations. nodh stores only the prefix name, never the access key or secret, so
 * there is nothing to create or edit here. A prefix is entered or changed on the Locations page.
 */
function S3CredentialsTab() {
  const locations = useLocations();
  const groups = groupS3CredentialPrefixes(locations.data);

  return (
    <section className="flow-detail-section" aria-labelledby="settings-s3-credentials-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="settings-s3-credentials-heading">S3 credential prefixes</h2>
          <p>
            Every credential environment prefix in use, and the Locations that use it. nodh reads
            the access key and secret from the environment at each prefix. It never stores them.
          </p>
        </div>
      </div>
      {groups.length > 0 ? (
        <>
          <dl className="flow-detail-settings__list">
            {groups.map((group) => (
              <div key={group.prefix}>
                <dt>{group.prefix}</dt>
                <dd>
                  Used by {group.locationNames.join(", ")}. Reads {group.prefix}_ACCESS_KEY_ID and{" "}
                  {group.prefix}_SECRET_ACCESS_KEY from the environment.
                </dd>
              </div>
            ))}
          </dl>
          <p className="settings-tab__links">
            Add or change a prefix on the <Link to="/locations">Locations</Link> page.
          </p>
        </>
      ) : (
        <EmptyState
          title="No S3 credential prefixes yet"
          description="Add an S3 Location to create one. nodh reads its access key and secret from the environment, using the prefix you choose there."
          action={
            <Button type="button" variant="secondary" asChild>
              <Link to="/locations">Go to Locations</Link>
            </Button>
          }
        />
      )}
    </section>
  );
}

export function SettingsPage() {
  // A link such as "Settings › Backups" opens the tab it names.
  const linkedTab = (useLocation().state as { tab?: SettingsTab } | null)?.tab;
  const [activeTab, setActiveTab] = useState<SettingsTab>(linkedTab ?? "general");

  return (
    <main className="page" id="main-content">
      <Tabs
        value={activeTab}
        onValueChange={(value) => setActiveTab(value as SettingsTab)}
        className="flow-detail-tabs"
      >
        <PageHeader
          eyebrow="Workspace"
          title="Settings"
          description="Defaults for every Flow. A Location or a Flow can change them for itself."
          nav={
            <TabsList aria-label="Settings sections">
              <TabsTrigger value="general">General</TabsTrigger>
              <TabsTrigger value="backups">Backups</TabsTrigger>
              <TabsTrigger value="s3-credentials">S3 credentials</TabsTrigger>
              <TabsTrigger value="advanced">Advanced</TabsTrigger>
            </TabsList>
          }
        />
        <TabsContent value="general">
          <GeneralTab />
        </TabsContent>
        <TabsContent value="backups">
          <BackupsTab />
        </TabsContent>
        <TabsContent value="s3-credentials">
          <S3CredentialsTab />
        </TabsContent>
        <TabsContent value="advanced">
          <AdvancedTab />
        </TabsContent>
      </Tabs>
    </main>
  );
}
