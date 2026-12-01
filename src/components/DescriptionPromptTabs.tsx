import { Tabs } from "@arco-design/web-react";
import type { ReactNode } from "react";

export function DescriptionPromptTabs({ description, prompt, promptLabel, action }: {
  description: ReactNode;
  prompt: ReactNode;
  promptLabel: string;
  action?: ReactNode;
}) {
  return <Tabs className="description-prompt-tabs" size="small" headerPadding={false} destroyOnHide
    animation={{ inkBar: true }} extra={action}>
    <Tabs.TabPane key="description" title="描述">{description}</Tabs.TabPane>
    <Tabs.TabPane key="prompt" title={promptLabel}>{prompt}</Tabs.TabPane>
    <Tabs.TabPane key="compare" title="对照">
      <div className="description-prompt-comparison">
        <div><div className="description-prompt-label">描述</div>{description}</div>
        <div><div className="description-prompt-label">{promptLabel}</div>{prompt}</div>
      </div>
    </Tabs.TabPane>
  </Tabs>;
}
