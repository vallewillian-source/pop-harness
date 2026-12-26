import type { ComponentType } from "react";
import Svg, { Circle, Ellipse, Path, Rect } from "react-native-svg";

export type IconProps = {
    size?: number;
    color?: string;
    label?: string;
};

export type IconComponent = ComponentType<IconProps>;

type GlyphElement =
    | { type: "path"; d: string }
    | { type: "circle"; cx: number; cy: number; r: number }
    | { type: "rect"; x: number; y: number; width: number; height: number; rx: number }
    | { type: "ellipse"; cx: number; cy: number; rx: number; ry: number };

export const GLYPH_STROKE_WIDTH = 1.8;
export const GLYPH_VIEWBOX = "0 0 24 24";

function renderElement(element: GlyphElement, key: number) {
    if (element.type === "path") return <Path key={key} d={element.d} />;
    if (element.type === "circle")
        return <Circle key={key} cx={element.cx} cy={element.cy} r={element.r} />;
    if (element.type === "rect")
        return (
            <Rect
                key={key}
                x={element.x}
                y={element.y}
                width={element.width}
                height={element.height}
                rx={element.rx}
            />
        );
    return (
        <Ellipse
            key={key}
            cx={element.cx}
            cy={element.cy}
            rx={element.rx}
            ry={element.ry}
        />
    );
}

function createIcon(elements: readonly GlyphElement[]): IconComponent {
    return function SofaGlyph({ size = 16, color, label }: IconProps) {
        return (
            <Svg
                width={size}
                height={size}
                viewBox={GLYPH_VIEWBOX}
                fill="none"
                stroke={color ?? "currentColor"}
                strokeWidth={GLYPH_STROKE_WIDTH}
                strokeLinecap="round"
                strokeLinejoin="round"
                accessibilityLabel={label}
                accessible={label !== undefined}
            >
                {elements.map((element, index) => renderElement(element, index))}
            </Svg>
        );
    };
}

const glyphs = {
    IconAddressBook: [{ type: "rect", x: 5, y: 3, width: 15, height: 18, rx: 2.5 }, { type: "path", d: "M9 3v18M12.5 8.5h4.5M12.5 12h4.5M12.5 15.5h2.5" }, { type: "path", d: "M3 7h2M3 12h2M3 17h2" }],
    IconAlertCircle: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "M12 8v4.5M12 16h.01" }],
    IconAlertTriangle: [{ type: "path", d: "M10.3 3.9 2.6 17.2A2 2 0 0 0 4.3 20.2h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z" }, { type: "path", d: "M12 9v4M12 17h.01" }],
    IconArrowLeft: [{ type: "path", d: "M19 12H5m0 0 6-6m-6 6 6 6" }],
    IconArrowRight: [{ type: "path", d: "M5 12h14m0 0-6-6m6 6-6 6" }],
    IconAudio: [{ type: "path", d: "M4 10v4M8 6.5v11M12 4v16M16 6.5v11M20 10v4" }],
    IconBarChart: [{ type: "path", d: "M4 20V10M10 20V4M16 20v-7M22 20H2" }],
    IconBell: [{ type: "path", d: "M18 8a6 6 0 1 0-12 0c0 4-2 5-2 5h16s-2-1-2-5Z" }, { type: "path", d: "M13.7 19a2 2 0 0 1-3.4 0" }],
    IconBot: [{ type: "rect", x: 4, y: 8, width: 16, height: 12, rx: 3 }, { type: "path", d: "M12 4v4M9 14h.01M15 14h.01" }],
    IconBuilding: [{ type: "path", d: "M4 21V5a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v16" }, { type: "path", d: "M15 9h3a2 2 0 0 1 2 2v10M2 21h20M8 7h3M8 11h3M8 15h3" }],
    IconCalendar: [{ type: "rect", x: 3, y: 5, width: 18, height: 16, rx: 2.5 }, { type: "path", d: "M8 3v4M16 3v4M3 10h18" }],
    IconCheck: [{ type: "path", d: "m5 13 4.5 4.5L19 7" }],
    IconCheckCircle: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "m8.5 12.2 2.4 2.4 4.6-4.9" }],
    IconChevronDown: [{ type: "path", d: "m6 9.5 6 6 6-6" }],
    IconChevronLeft: [{ type: "path", d: "m14.5 6-6 6 6 6" }],
    IconChevronRight: [{ type: "path", d: "m9.5 6 6 6-6 6" }],
    IconChevronUp: [{ type: "path", d: "m6 14.5 6-6 6 6" }],
    IconClock: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "M12 7.5V12l3 2" }],
    IconClose: [{ type: "path", d: "M6 6l12 12M18 6 6 18" }],
    IconCopy: [{ type: "rect", x: 9, y: 9, width: 12, height: 12, rx: 2.5 }, { type: "path", d: "M15 5.5A2.5 2.5 0 0 0 12.5 3h-7A2.5 2.5 0 0 0 3 5.5v7A2.5 2.5 0 0 0 5.5 15" }],
    IconDatabase: [{ type: "ellipse", cx: 12, cy: 5.5, rx: 8, ry: 3 }, { type: "path", d: "M4 5.5v13c0 1.7 3.6 3 8 3s8-1.3 8-3v-13M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3" }],
    IconDownload: [{ type: "path", d: "M12 3v12m0 0 4.5-4.5M12 15l-4.5-4.5M4 20h16" }],
    IconEmoji: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "M9 10h.01M15 10h.01M8.5 14s1.3 2 3.5 2 3.5-2 3.5-2" }],
    IconExternalLink: [{ type: "path", d: "M14 4h6v6M20 4l-8.5 8.5" }, { type: "path", d: "M18 14v4.5A2.5 2.5 0 0 1 15.5 21h-9A2.5 2.5 0 0 1 4 18.5v-9A2.5 2.5 0 0 1 6.5 7H11" }],
    IconEye: [{ type: "path", d: "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z" }, { type: "circle", cx: 12, cy: 12, r: 3 }],
    IconEyeOff: [{ type: "path", d: "M4 4l16 16" }, { type: "path", d: "M9.6 5.9A9 9 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a17 17 0 0 1-2.9 4M6.3 8A17 17 0 0 0 2.5 12S6 18.5 12 18.5a9 9 0 0 0 3.3-.6" }],
    IconFile: [{ type: "path", d: "M14 3H7.5A2.5 2.5 0 0 0 5 5.5v13A2.5 2.5 0 0 0 7.5 21h9a2.5 2.5 0 0 0 2.5-2.5V8Z" }, { type: "path", d: "M14 3v5h5" }],
    IconFilter: [{ type: "path", d: "M3 5h18l-7 8v6l-4-2v-4Z" }],
    IconFolder: [{ type: "path", d: "M3 7.5A2.5 2.5 0 0 1 5.5 5h3.2a2 2 0 0 1 1.6.8l.9 1.2h7.3A2.5 2.5 0 0 1 21 9.5v7A2.5 2.5 0 0 1 18.5 19h-13A2.5 2.5 0 0 1 3 16.5Z" }],
    IconGear: [{ type: "circle", cx: 12, cy: 12, r: 3 }, { type: "path", d: "M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-2.9 1.2v.1a2 2 0 1 1-4 0v-.2a1.7 1.7 0 0 0-3-1.1l-.1-.1a2 2 0 1 1-2.8-2.8l.1-.1A1.7 1.7 0 0 0 3 14.6a2 2 0 1 1 0-4h.2a1.7 1.7 0 0 0 1.1-3l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3H9a1.7 1.7 0 0 0 1-1.6V3a2 2 0 1 1 4 0v.2a1.7 1.7 0 0 0 2.9 1.2l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0 1.2 2.9H21a2 2 0 1 1 0 4h-.2a1.7 1.7 0 0 0-1.5 1Z" }],
    IconGrid: [{ type: "rect", x: 3, y: 3, width: 7.5, height: 7.5, rx: 2 }, { type: "rect", x: 13.5, y: 3, width: 7.5, height: 7.5, rx: 2 }, { type: "rect", x: 3, y: 13.5, width: 7.5, height: 7.5, rx: 2 }, { type: "rect", x: 13.5, y: 13.5, width: 7.5, height: 7.5, rx: 2 }],
    IconInfo: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "M12 11v5.5M12 8h.01" }],
    IconKey: [{ type: "circle", cx: 8, cy: 14, r: 4 }, { type: "path", d: "m11 11 8-8m-2 2 2 2m-5 1 2 2" }],
    IconLink: [{ type: "path", d: "M10 13.5a3.5 3.5 0 0 0 5 0l3-3a3.5 3.5 0 0 0-5-5l-1 1" }, { type: "path", d: "M14 10.5a3.5 3.5 0 0 0-5 0l-3 3a3.5 3.5 0 0 0 5 5l1-1" }],
    IconList: [{ type: "path", d: "M8 6h13M8 12h13M8 18h13M3.5 6h.01M3.5 12h.01M3.5 18h.01" }],
    IconLock: [{ type: "rect", x: 4, y: 10, width: 16, height: 11, rx: 2.5 }, { type: "path", d: "M8 10V7a4 4 0 0 1 8 0v3" }],
    IconLogOut: [{ type: "path", d: "M15 4h2.5A2.5 2.5 0 0 1 20 6.5v11a2.5 2.5 0 0 1-2.5 2.5H15" }, { type: "path", d: "M11 16.5 15.5 12 11 7.5M15 12H4" }],
    IconMail: [{ type: "rect", x: 3, y: 5, width: 18, height: 14, rx: 2.5 }, { type: "path", d: "m4 7.5 8 5.5 8-5.5" }],
    IconMapPin: [{ type: "path", d: "M12 21s7-5.5 7-11a7 7 0 1 0-14 0c0 5.5 7 11 7 11Z" }, { type: "circle", cx: 12, cy: 10, r: 2.5 }],
    IconMessage: [{ type: "path", d: "M20 12.5c0 3.9-3.6 7-8 7a9 9 0 0 1-2.6-.4L5 20.5l1.3-3.4A6.6 6.6 0 0 1 4 12.5c0-3.9 3.6-7 8-7s8 3.1 8 7Z" }],
    IconMic: [{ type: "path", d: "M12 3.5a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0v-5a3 3 0 0 0-3-3Z" }, { type: "path", d: "M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3M8.5 21h7" }],
    IconMinus: [{ type: "path", d: "M5 12h14" }],
    IconMoreHorizontal: [{ type: "path", d: "M6 12h.01M12 12h.01M18 12h.01" }],
    IconPause: [{ type: "path", d: "M9 5v14M15 5v14" }],
    IconPencil: [{ type: "path", d: "M4 20h4l10.5-10.5a2.5 2.5 0 0 0-3.5-3.5L4.5 16.5Z" }, { type: "path", d: "m14 7 3 3" }],
    IconPhone: [{ type: "path", d: "M6.5 3h2l1.5 4-2 1.5a12 12 0 0 0 5.5 5.5l1.5-2 4 1.5v2A3 3 0 0 1 16 18.5 13.5 13.5 0 0 1 5.5 8 3 3 0 0 1 6.5 3Z" }],
    IconPlay: [{ type: "path", d: "M7 5.5l11 6.5-11 6.5Z" }],
    IconPlus: [{ type: "path", d: "M12 5v14M5 12h14" }],
    IconRefresh: [{ type: "path", d: "M20 5v5h-5" }, { type: "path", d: "M19.5 10a8 8 0 1 0-1.4 6" }],
    IconSearch: [{ type: "circle", cx: 11, cy: 11, r: 7 }, { type: "path", d: "m16.5 16.5 4 4" }],
    IconSend: [{ type: "path", d: "M21 3 10.5 13.5M21 3l-7 18-3.5-7.5L3 10Z" }],
    IconShield: [{ type: "path", d: "M12 3l7 3v6c0 4.4-3 7.6-7 9-4-1.4-7-4.6-7-9V6Z" }],
    IconSliders: [{ type: "path", d: "M4 7h10M18 7h2M4 17h4M12 17h8M14 4v6M8 14v6" }],
    IconSortAsc: [{ type: "path", d: "M12 19V5m0 0-5 5m5-5 5 5" }],
    IconSortDesc: [{ type: "path", d: "M12 5v14m0 0 5-5m-5 5-5-5" }],
    IconStar: [{ type: "path", d: "m12 4 2.5 5.2 5.5.8-4 3.9 1 5.6-5-2.7-5 2.7 1-5.6-4-3.9 5.5-.8Z" }],
    IconTag: [{ type: "path", d: "M11.5 3H5a2 2 0 0 0-2 2v6.5a2 2 0 0 0 .6 1.4l7.5 7.5a2 2 0 0 0 2.8 0l6.5-6.5a2 2 0 0 0 0-2.8L13 3.6a2 2 0 0 0-1.5-.6Z" }, { type: "path", d: "M7.5 7.5h.01" }],
    IconTrash: [{ type: "path", d: "M4 7h16M9.5 7V4.5h5V7M6 7l1 13h10l1-13" }, { type: "path", d: "M10 11v5M14 11v5" }],
    IconUpload: [{ type: "path", d: "M12 21V9m0 0 4.5 4.5M12 9l-4.5 4.5M4 4h16" }],
    IconUser: [{ type: "circle", cx: 12, cy: 8.5, r: 4 }, { type: "path", d: "M4.5 20.5a7.5 7.5 0 0 1 15 0" }],
    IconUsers: [{ type: "circle", cx: 9.5, cy: 8.5, r: 3.5 }, { type: "path", d: "M3 20.5a6.5 6.5 0 0 1 13 0" }, { type: "path", d: "M16 5.3a3.5 3.5 0 0 1 0 6.4M18 14.6a6.5 6.5 0 0 1 3 5.9" }],
    IconWorkflow: [{ type: "rect", x: 3, y: 3, width: 7, height: 6, rx: 2 }, { type: "rect", x: 14, y: 15, width: 7, height: 6, rx: 2 }, { type: "path", d: "M6.5 9v4.5a2 2 0 0 0 2 2h5.5" }, { type: "path", d: "m12.5 13.5 2 2-2 2" }],
    IconXCircle: [{ type: "circle", cx: 12, cy: 12, r: 8.5 }, { type: "path", d: "m9.5 9.5 5 5M14.5 9.5l-5 5" }],
} as const satisfies Record<string, readonly GlyphElement[]>;

export const IconAddressBook = createIcon(glyphs.IconAddressBook);
export const IconAlertCircle = createIcon(glyphs.IconAlertCircle);
export const IconAlertTriangle = createIcon(glyphs.IconAlertTriangle);
export const IconArrowLeft = createIcon(glyphs.IconArrowLeft);
export const IconArrowRight = createIcon(glyphs.IconArrowRight);
export const IconAudio = createIcon(glyphs.IconAudio);
export const IconBarChart = createIcon(glyphs.IconBarChart);
export const IconBell = createIcon(glyphs.IconBell);
export const IconBot = createIcon(glyphs.IconBot);
export const IconBuilding = createIcon(glyphs.IconBuilding);
export const IconCalendar = createIcon(glyphs.IconCalendar);
export const IconCheck = createIcon(glyphs.IconCheck);
export const IconCheckCircle = createIcon(glyphs.IconCheckCircle);
export const IconChevronDown = createIcon(glyphs.IconChevronDown);
export const IconChevronLeft = createIcon(glyphs.IconChevronLeft);
export const IconChevronRight = createIcon(glyphs.IconChevronRight);
export const IconChevronUp = createIcon(glyphs.IconChevronUp);
export const IconClock = createIcon(glyphs.IconClock);
export const IconClose = createIcon(glyphs.IconClose);
export const IconCopy = createIcon(glyphs.IconCopy);
export const IconDatabase = createIcon(glyphs.IconDatabase);
export const IconDownload = createIcon(glyphs.IconDownload);
export const IconEmoji = createIcon(glyphs.IconEmoji);
export const IconExternalLink = createIcon(glyphs.IconExternalLink);
export const IconEye = createIcon(glyphs.IconEye);
export const IconEyeOff = createIcon(glyphs.IconEyeOff);
export const IconFile = createIcon(glyphs.IconFile);
export const IconFilter = createIcon(glyphs.IconFilter);
export const IconFolder = createIcon(glyphs.IconFolder);
export const IconGear = createIcon(glyphs.IconGear);
export const IconGrid = createIcon(glyphs.IconGrid);
export const IconInfo = createIcon(glyphs.IconInfo);
export const IconKey = createIcon(glyphs.IconKey);
export const IconLink = createIcon(glyphs.IconLink);
export const IconList = createIcon(glyphs.IconList);
export const IconLock = createIcon(glyphs.IconLock);
export const IconLogOut = createIcon(glyphs.IconLogOut);
export const IconMail = createIcon(glyphs.IconMail);
export const IconMapPin = createIcon(glyphs.IconMapPin);
export const IconMessage = createIcon(glyphs.IconMessage);
export const IconMic = createIcon(glyphs.IconMic);
export const IconMinus = createIcon(glyphs.IconMinus);
export const IconMoreHorizontal = createIcon(glyphs.IconMoreHorizontal);
export const IconPause = createIcon(glyphs.IconPause);
export const IconPencil = createIcon(glyphs.IconPencil);
export const IconPhone = createIcon(glyphs.IconPhone);
export const IconPlay = createIcon(glyphs.IconPlay);
export const IconPlus = createIcon(glyphs.IconPlus);
export const IconRefresh = createIcon(glyphs.IconRefresh);
export const IconSearch = createIcon(glyphs.IconSearch);
export const IconSend = createIcon(glyphs.IconSend);
export const IconShield = createIcon(glyphs.IconShield);
export const IconSliders = createIcon(glyphs.IconSliders);
export const IconSortAsc = createIcon(glyphs.IconSortAsc);
export const IconSortDesc = createIcon(glyphs.IconSortDesc);
export const IconStar = createIcon(glyphs.IconStar);
export const IconTag = createIcon(glyphs.IconTag);
export const IconTrash = createIcon(glyphs.IconTrash);
export const IconUpload = createIcon(glyphs.IconUpload);
export const IconUser = createIcon(glyphs.IconUser);
export const IconUsers = createIcon(glyphs.IconUsers);
export const IconWorkflow = createIcon(glyphs.IconWorkflow);
export const IconXCircle = createIcon(glyphs.IconXCircle);

export const ALL_ICONS: Record<string, IconComponent> = {
    IconAddressBook,
    IconAlertCircle,
    IconAlertTriangle,
    IconArrowLeft,
    IconArrowRight,
    IconAudio,
    IconBarChart,
    IconBell,
    IconBot,
    IconBuilding,
    IconCalendar,
    IconCheck,
    IconCheckCircle,
    IconChevronDown,
    IconChevronLeft,
    IconChevronRight,
    IconChevronUp,
    IconClock,
    IconClose,
    IconCopy,
    IconDatabase,
    IconDownload,
    IconEmoji,
    IconExternalLink,
    IconEye,
    IconEyeOff,
    IconFile,
    IconFilter,
    IconFolder,
    IconGear,
    IconGrid,
    IconInfo,
    IconKey,
    IconLink,
    IconList,
    IconLock,
    IconLogOut,
    IconMail,
    IconMapPin,
    IconMessage,
    IconMic,
    IconMinus,
    IconMoreHorizontal,
    IconPause,
    IconPencil,
    IconPhone,
    IconPlay,
    IconPlus,
    IconRefresh,
    IconSearch,
    IconSend,
    IconShield,
    IconSliders,
    IconSortAsc,
    IconSortDesc,
    IconStar,
    IconTag,
    IconTrash,
    IconUpload,
    IconUser,
    IconUsers,
    IconWorkflow,
    IconXCircle,
};

export const GLYPHS = glyphs;

