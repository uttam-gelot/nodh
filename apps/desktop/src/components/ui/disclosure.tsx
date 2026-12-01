import * as Collapsible from "@radix-ui/react-collapsible";
import { ChevronDown } from "lucide-react";
import type { ReactNode } from "react";

type DisclosureProps = {
  title: string;
  children: ReactNode;
  defaultOpen?: boolean;
};

export function Disclosure({ title, children, defaultOpen = false }: DisclosureProps) {
  return (
    <Collapsible.Root className="disclosure" defaultOpen={defaultOpen}>
      <Collapsible.Trigger className="disclosure__trigger">
        <span>{title}</span>
        <ChevronDown className="disclosure__chevron" size={16} aria-hidden="true" />
      </Collapsible.Trigger>
      <Collapsible.Content className="disclosure__content">{children}</Collapsible.Content>
    </Collapsible.Root>
  );
}
