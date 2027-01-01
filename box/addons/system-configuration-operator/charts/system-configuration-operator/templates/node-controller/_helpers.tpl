{{- define "system-configuration-operator.nodeConfigurationEnabled" -}}
{{- if has "node-configuration" .Values.controllers }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.selectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.serviceAccountName" -}}
{{- if .Values.serviceAccount.create }}
{{- default (include "system-configuration-operator.fullname" .) .Values.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.serviceAccount.name }}
{{- end }}
{{- end }}
