CREATE UNIQUE INDEX ux_integrations_whatsapp_connected_phone
    ON integrations (
        CASE
            WHEN json_valid(config_json)
            THEN CASE
                WHEN json_type(config_json, '$.phone') = 'text'
                THEN NULLIF(trim(json_extract(config_json, '$.phone')), '')
            END
        END
    )
    WHERE kind = 'whatsapp'
      AND status <> 'archived'
      AND connection_state = 'connected'
      AND CASE
            WHEN json_valid(config_json)
            THEN CASE
                WHEN json_type(config_json, '$.phone') = 'text'
                THEN NULLIF(trim(json_extract(config_json, '$.phone')), '')
            END
          END IS NOT NULL;
