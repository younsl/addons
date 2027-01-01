{{- define "system-configuration-operator.agentName" -}}
{{- printf "%s-agent" (include "system-configuration-operator.fullname" .) | trunc 63 | trimSuffix "-" }}
{{- end }}

{{- define "system-configuration-operator.agentSelectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}-agent
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.agentServiceAccountName" -}}
{{- if .Values.agent.serviceAccount.create }}
{{- default (include "system-configuration-operator.agentName" .) .Values.agent.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.agent.serviceAccount.name }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.agentTemplateName" -}}
{{- printf "%s-agent-template" (include "system-configuration-operator.fullname" .) | trunc 63 | trimSuffix "-" }}
{{- end }}
