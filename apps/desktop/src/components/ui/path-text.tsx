import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/**
 * Splits a path before its last part: "/Users/me/Photos/2024" gives "/Users/me/Photos"
 * and "/2024". The last part is what tells two paths apart, so it is the part kept.
 */
export function splitPath(path: string): { head: string; tail: string } {
  const trimmed = path.replace(/[\\/]+$/, "");
  const cut = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  // No cut at the root, and none inside "s3://", where the last part is the bucket.
  if (cut <= 0 || trimmed[cut - 1] === "/") return { head: "", tail: path };
  return { head: path.slice(0, cut), tail: path.slice(cut) };
}

/**
 * A path on one line. When it does not fit, the middle gives way to "…" and the last
 * part stays, and hover shows the full path. The text content is the full path, so
 * screen readers, search and copy see all of it.
 */
export function PathText({ path, className }: { path: string; className?: string }) {
  const { head, tail } = splitPath(path);
  return (
    <Tooltip content={<span className="path-text__full">{path}</span>}>
      <span className={cn("path-text", className)}>
        {head ? <span className="path-text__head">{head}</span> : null}
        <span className="path-text__tail">{tail}</span>
      </span>
    </Tooltip>
  );
}
