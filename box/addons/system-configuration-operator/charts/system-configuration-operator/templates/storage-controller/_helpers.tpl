{{- define "system-configuration-operator.storageEnabled" -}}
{{- if without .Values.controllers "node-configuration" }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.orphanPvcCleanupEnabled" -}}
{{- if and (has "unused-volume-scan" .Values.controllers) .Values.storage.orphanPvcCleanup.enabled }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.storageName" -}}
{{- printf "%s-storage" (include "system-configuration-operator.fullname" . | trunc 55 | trimSuffix "-") }}
{{- end }}

{{- define "system-configuration-operator.storageSelectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}-storage
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.storageServiceAccountName" -}}
{{- if .Values.storageController.serviceAccount.create }}
{{- default (include "system-configuration-operator.storageName" .) .Values.storageController.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.storageController.serviceAccount.name }}
{{- end }}
{{- end }}
