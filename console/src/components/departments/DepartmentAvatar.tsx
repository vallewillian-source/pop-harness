import type { CSSProperties } from "react";
import "../../styles/department-avatar.css";

export type DepartmentAvatarProps = {
    id: string;
    name: string;
    className?: string;
    size?: number;
};

const DEPARTMENT_TONES = 4;

export function departmentTone(id: string): number {
    let hash = 0;
    for (let index = 0; index < id.length; index += 1) {
        hash = (hash * 31 + id.charCodeAt(index)) | 0;
    }
    return Math.abs(hash) % DEPARTMENT_TONES;
}

export function departmentInitial(name: string): string {
    const trimmed = name.trim();
    return trimmed === "" ? "?" : trimmed.charAt(0).toUpperCase();
}

export function DepartmentAvatar({ id, name, className, size }: DepartmentAvatarProps) {
    const style: CSSProperties | undefined =
        size === undefined
            ? undefined
            : {
                  width: size,
                  height: size,
                  fontSize: Math.max(9, Math.round(size * 0.45)),
              };
    return (
        <span
            className={`poph-department-avatar poph-department-avatar--tone-${departmentTone(id)}${
                className === undefined ? "" : ` ${className}`
            }`}
            style={style}
            aria-hidden="true"
        >
            {departmentInitial(name)}
        </span>
    );
}
