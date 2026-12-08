import { SofaButton, type SofaButtonProps } from "@sofacoding/sofa-ui";
import "../styles/button-mini.css";

export type MiniButtonProps = Omit<SofaButtonProps, "size">;

/** SofaButton in the "mini" size: 30 px tall, 12 px text. */
export function MiniButton({ className, ...props }: MiniButtonProps) {
    const classes = className === undefined ? "poph-button-mini" : `poph-button-mini ${className}`;
    return <SofaButton {...props} size="sm" className={classes} />;
}
