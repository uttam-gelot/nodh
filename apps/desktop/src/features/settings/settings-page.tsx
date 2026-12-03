import { useState, type ReactNode } from "react";
import { Link } from "react-router-dom";

import { PageHeader } from "@/app/page-shell";
import {
  useAppBootstrap,
  useGlobalAdvancedBackupOverrides,
  useGlobalExcludes,
  useGlobalPruneDays,
  useGlobalStopBehavior,
  useLocations,
  useSetAdvancedBackupSetting,
  useSetGlobalExcludes,
  useSetPruneDays,
  useSetStopBehavior,
  useUnsetAdvancedBackupSetting,
  useUnsetPruneDays,
  useUnsetStopBehavior,
} from "@/app/queries";
import type { AdvancedBackupKey } from "@/app/api";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PatternListEditor } from "@/features/excludes/pattern-list-editor";
import { ChoiceSetting, NumberSetting, formatDays } from "@/features/settings/inheritable-setting";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  BOOLEAN_OPTIONS,
  DURABILITY_HINT,
  DURABILITY_OPTIONS,
  FILES_CACHE_OPTIONS,
  STOP_BEHAVIOR_OPTIONS,
  formatWriters,
} from "@/lib/advanced-backup-options";
import { CommandLineToolSetting } from "@/features/settings/command-line-tool";
import { ThemePicker } from "@/features/settings/theme-picker";
import type { LocationSummary } from "@/schemas/app-bootstrap";
import { getUserFacingMessage } from "@/lib/errors";

type SettingsTab = "general" | "backups" | "exclusions" | "s3-credentials";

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
          <p>How nodh looks on this Mac, and the command-line tool.</p>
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
        <CommandLineToolSetting />
      </dl>
    </section>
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
      hint="How long a deleted file's backup copy is kept. A Location or Flow can set its own value."
    />
  );
}

/** The global `stop_behavior` default. Only one behavior exists today. */
function GlobalStopBehaviorControl() {
  const behavior = useGlobalStopBehavior();
  const setBehavior = useSetStopBehavior();
  const unsetBehavior = useUnsetStopBehavior();
  const own = behavior.data ?? null;

  return (
    <ChoiceSetting
      label="Stop behavior"
      value={{ own, effective: own ?? "after_current_file", source: "the built-in default" }}
      options={STOP_BEHAVIOR_OPTIONS}
      unsetText="Stops after the current file."
      inheritLabel="Built-in"
      isPending={setBehavior.isPending || unsetBehavior.isPending}
      onSelect={() =>
        setBehavior.mutateAsync({ scope: "global", id: null, value: "after_current_file" })
      }
      onReset={() => unsetBehavior.mutateAsync({ scope: "global", id: null })}
    />
  );
}

/**
 * The global defaults for the four advanced backup flags. A missing value means the
 * engine picks one, so the first segment reads "Engine default" rather than "Inherit".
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

  const choices: {
    key: AdvancedBackupKey;
    label: string;
    options: typeof BOOLEAN_OPTIONS;
    hint?: string;
  }[] = [
    { key: "files_cache", label: "Change-detection cache", options: FILES_CACHE_OPTIONS },
    { key: "ignore_inode", label: "Ignore inode on change checks", options: BOOLEAN_OPTIONS },
    { key: "clone_files", label: "Clone files on destination", options: BOOLEAN_OPTIONS },
    { key: "durability", label: "Durability", options: DURABILITY_OPTIONS, hint: DURABILITY_HINT },
  ];

  return (
    <>
      <NumberSetting
        label="Writer threads"
        value={formatted(writers, formatWriters)}
        initial={writers}
        unsetText="Not set. The engine picks the number of writers."
        min={1}
        max={64}
        unit="writers"
        resetTo="the engine's choice"
        isPending={isPending}
        onSave={(value) => set("writers", String(value))}
        onReset={() => unset("writers")}
      />
      {choices.map((choice) => {
        const own = overrides.data?.[choice.key] ?? null;
        return (
          <ChoiceSetting
            key={choice.key}
            label={choice.label}
            value={{ own, effective: own }}
            options={choice.options}
            unsetText="Uses the engine's default."
            inheritLabel="Engine default"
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

function OverrideLinks() {
  return (
    <p className="settings-tab__links">
      A Location sets its own value on the <Link to="/locations">Locations</Link> page. A Flow sets
      its own value on its <Link to="/flows">Settings tab</Link>.
    </p>
  );
}

function BackupsTab() {
  return (
    <section className="flow-detail-section" aria-labelledby="settings-backups-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="settings-backups-heading">Backup defaults</h2>
          <p>Every Flow uses these values unless its Location or the Flow sets its own.</p>
        </div>
      </div>
      <dl className="flow-detail-settings__list">
        <GlobalPruneDaysControl />
        <GlobalStopBehaviorControl />
        <GlobalAdvancedBackupControls />
      </dl>
      <OverrideLinks />
    </section>
  );
}

/**
 * The global exclude list. Every backup run skips these paths, then also skips the
 * Flow's own patterns. Each add or remove saves at once, so there is no Save button to
 * forget. Removing the last pattern clears the setting.
 */
function ExclusionsTab() {
  const excludes = useGlobalExcludes();
  const save = useSetGlobalExcludes();
  const saved = excludes.data ?? [];
  const store = (patterns: string[]) =>
    save.mutateAsync(patterns).then(
      () => true,
      () => false,
    );

  return (
    <section className="flow-detail-section" aria-labelledby="settings-exclusions-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="settings-exclusions-heading">Excluded from every backup</h2>
          <p>
            Every Flow skips paths that match these patterns. A Flow can add patterns of its own,
            and a Location or a Flow can skip any rule here.
          </p>
        </div>
      </div>
      {excludes.isError ? (
        <p className="form-field__error" role="alert">
          {getUserFacingMessage(excludes.error)}
        </p>
      ) : (
        <div className="settings-exclusions">
          <PatternListEditor
            id="global-exclude"
            title="Global rules"
            description={
              <>
                A pattern with a slash matches a path from the source folder, for example{" "}
                <code>build/**</code>. A pattern without a slash matches a name anywhere, for
                example <code>*.log</code>.
              </>
            }
            patterns={saved}
            emptyText="No global rules. Every Flow backs up all files, except its own patterns."
            disabled={excludes.isPending || save.isPending}
            onAdd={(pattern) => store([...saved, pattern])}
            onRemove={(pattern) => void store(saved.filter((item) => item !== pattern))}
          />
          {save.isError ? (
            <p className="form-field__error" role="alert">
              {getUserFacingMessage(save.error)}
            </p>
          ) : null}
        </div>
      )}
    </section>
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
  const [activeTab, setActiveTab] = useState<SettingsTab>("general");

  return (
    <main className="page" id="main-content">
      <PageHeader
        eyebrow="Workspace"
        title="Settings"
        description="Global defaults. Location and Flow settings live on their own detail pages."
      />
      <Tabs
        value={activeTab}
        onValueChange={(value) => setActiveTab(value as SettingsTab)}
        className="flow-detail-tabs"
      >
        <TabsList aria-label="Settings sections">
          <TabsTrigger value="general">General</TabsTrigger>
          <TabsTrigger value="backups">Backups</TabsTrigger>
          <TabsTrigger value="exclusions">Exclusions</TabsTrigger>
          <TabsTrigger value="s3-credentials">S3 credentials</TabsTrigger>
        </TabsList>
        <TabsContent value="general">
          <GeneralTab />
        </TabsContent>
        <TabsContent value="backups">
          <BackupsTab />
        </TabsContent>
        <TabsContent value="exclusions">
          <ExclusionsTab />
        </TabsContent>
        <TabsContent value="s3-credentials">
          <S3CredentialsTab />
        </TabsContent>
      </Tabs>
    </main>
  );
}
