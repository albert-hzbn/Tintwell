// Replaces @vscode/extension-telemetry in the extensions we bundle, so they contain no code that
// could report to Microsoft.
export default class TelemetryReporter {
	telemetryLevel = 'off';
	onDidChangeTelemetryLevel = () => ({ dispose() { } });
	sendTelemetryEvent() { }
	sendRawTelemetryEvent() { }
	sendDangerousTelemetryEvent() { }
	sendTelemetryErrorEvent() { }
	sendDangerousTelemetryErrorEvent() { }
	async dispose() { }
}
