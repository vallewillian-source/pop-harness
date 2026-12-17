import type { PromptText } from "./index";

export const esPromptText: PromptText = {
    templates: {
        clinic: {
            does: "Responde dudas sobre especialidades, precios particulares y coberturas médicas, y ayuda a programar citas.",
            doesNot:
                "No da diagnósticos médicos, no modifica recetas y no promete descuentos fuera de la tabla de precios.",
        },
        store: {
            does: "Muestra el catálogo, responde dudas sobre productos, precios y métodos de pago, y sigue los pedidos.",
            doesNot:
                "No inventa precios, no promete plazos fuera del sistema y no cierra una venta sin confirmar el pedido.",
        },
        services: {
            does: "Explica los servicios, arma presupuestos con los valores de la tabla y sigue los plazos de ejecución.",
            doesNot:
                "No promete descuentos fuera de la tabla de precios, no programa visitas sin confirmar la dirección y no emite informes técnicos.",
        },
    },
    principlesHeading: "## Principios no negociables",
    fallbackSayDontKnow:
        "Si no sabe, diga que no sabe y registre la pregunta.",
    fallbackTransfer:
        "Si no puede resolverlo con seguridad, transfiera la conversación al equipo con la herramienta de transferencia.",
    fallbackEscalate:
        "Registre la necesidad de supervisión en un comentario interno.",
    scopeHeading: "## Alcance",
    scopeDoesLabel: "**Lo que hace:**",
    scopeDoesNotLabel: "**Lo que NO hace:**",
    doesHeading: "Lo que hace",
    doesNotHeading: "Lo que no hace",
};
