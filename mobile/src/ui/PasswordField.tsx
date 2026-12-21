import { useState } from "react";
import { IconEye, IconEyeOff } from "../icons";
import { IconButton } from "./IconButton";
import { TextField, type TextFieldProps } from "./TextField";

export type PasswordFieldProps = Omit<TextFieldProps, "secureTextEntry" | "rightSlot"> & {
    showPasswordLabel?: string;
    hidePasswordLabel?: string;
};

export function PasswordField({
    showPasswordLabel = "Show password",
    hidePasswordLabel = "Hide password",
    ...props
}: PasswordFieldProps) {
    const [visible, setVisible] = useState(false);
    const toggleLabel = visible ? hidePasswordLabel : showPasswordLabel;
    return (
        <TextField
            {...props}
            secureTextEntry={!visible}
            rightSlot={
                <IconButton
                    testID={props.testID === undefined ? undefined : `${props.testID}-toggle`}
                    label={toggleLabel}
                    variant="ghost"
                    disabled={props.disabled === true}
                    onPress={() => setVisible((current) => !current)}
                >
                    {visible ? <IconEyeOff size={16} /> : <IconEye size={16} />}
                </IconButton>
            }
        />
    );
}
